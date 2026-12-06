use crate::cli::{wait_for_room, Checker, Fail, Waited};
use crate::lease::TTL_ONLY;
use crate::out::{decision_json, json_str, OUT_BUF};
use crate::units::{parse_needs, Needs};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

pub const LINE_MAX: usize = 64 * 1024;
pub const STATELESS: &str = "2026-07-28";
pub const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";
const WAIT_DEFAULT_S: u64 = 60;
const WAIT_MAX_S: u64 = 120;
const LEASE_MAX_S: u64 = 600;
const TOP_DEFAULT: usize = 5;
const TOP_MAX: usize = 20;

pub const TOOLS: &str = concat!(
    r#"{"tools":["#,
    r#"{"name":"check","description":"Ask whether this machine has room for new work. Call before spawning sub-agents, parallel jobs, builds, containers or model loads. Pass needs when you know the cost. Returns v (go, wait or deny), why, headroom and fits (how many jobs of that size fit).","inputSchema":{"type":"object","properties":{"needs":{"type":"string","description":"e.g. mem=2G,cpu=2,gpu=1G"},"profile":{"type":"string"},"lease_s":{"type":"integer","minimum":1,"maximum":600,"description":"reserve needs for this many seconds if go"}},"additionalProperties":false}},"#,
    r#"{"name":"wait","description":"Block until the machine has room (v go), without polling. On timeout returns timed_out true; call again or run fewer jobs.","inputSchema":{"type":"object","properties":{"needs":{"type":"string"},"profile":{"type":"string"},"timeout_s":{"type":"integer","minimum":1,"maximum":120}},"additionalProperties":false}},"#,
    r#"{"name":"top","description":"List the process groups using the most memory or CPU.","inputSchema":{"type":"object","properties":{"n":{"type":"integer","minimum":1,"maximum":20},"by":{"type":"string","enum":["mem","cpu"]}},"additionalProperties":false}}"#,
    r#"]}"#
);

enum Era {
    Legacy,
    Stateless,
}

struct Reply<'a> {
    out: &'a mut Vec<u8>,
}

impl Reply<'_> {
    fn open(&mut self, id: &Value) {
        self.out.clear();
        self.out.extend_from_slice(br#"{"jsonrpc":"2.0","id":"#);
        let _ = serde_json::to_writer(&mut *self.out, id);
    }

    fn result(&mut self, id: &Value, body: &[u8]) {
        self.open(id);
        self.out.extend_from_slice(br#","result":"#);
        self.out.extend_from_slice(body);
        self.out.push(b'}');
    }

    fn error(&mut self, id: &Value, code: i32, message: &str, data: Option<&[u8]>) {
        self.open(id);
        let _ = write!(self.out, r#","error":{{"code":{code},"message":"#);
        json_str(self.out, message);
        if let Some(data) = data {
            self.out.extend_from_slice(br#","data":"#);
            self.out.extend_from_slice(data);
        }
        self.out.extend_from_slice(b"}}");
    }
}

pub struct Server {
    checker: Option<Checker>,
    out: Vec<u8>,
    body: Vec<u8>,
    text: Vec<u8>,
}

impl Default for Server {
    fn default() -> Server {
        Server {
            checker: None,
            out: Vec::with_capacity(OUT_BUF),
            body: Vec::with_capacity(OUT_BUF),
            text: Vec::with_capacity(OUT_BUF),
        }
    }
}

pub fn serve() -> Result<(), String> {
    let mut server = Server::default();
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let mut buf = vec![0u8; LINE_MAX];
    let mut len = 0;
    let mut discarding = false;
    loop {
        while let Some(nl) = buf[..len].iter().position(|&b| b == b'\n') {
            if discarding {
                discarding = false;
            } else if server.handle(&buf[..nl]) {
                emit(&mut output, &server.out)?;
            }
            buf.copy_within(nl + 1..len, 0);
            len -= nl + 1;
        }
        if len == buf.len() {
            if !discarding {
                server.too_long();
                emit(&mut output, &server.out)?;
                discarding = true;
            }
            len = 0;
        }
        match input.read(&mut buf[len..]) {
            Ok(0) => {
                if len > 0 && !discarding && server.handle(&buf[..len]) {
                    emit(&mut output, &server.out)?;
                }
                return Ok(());
            }
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("reading stdin: {e}")),
        }
    }
}

fn emit(w: &mut impl Write, line: &[u8]) -> Result<(), String> {
    w.write_all(line)
        .and_then(|_| w.write_all(b"\n"))
        .and_then(|_| w.flush())
        .map_err(|e| format!("writing stdout: {e}"))
}

impl Server {
    pub fn output(&self) -> &[u8] {
        &self.out
    }

    fn too_long(&mut self) {
        Reply { out: &mut self.out }.error(&Value::Null, -32600, "line longer than 64 KiB", None);
    }

    pub fn handle(&mut self, line: &[u8]) -> bool {
        let line = crate::signals::linux::trim(line);
        if line.is_empty() {
            return false;
        }
        let msg: Value = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(_) => {
                Reply { out: &mut self.out }.error(&Value::Null, -32700, "parse error", None);
                return true;
            }
        };
        let Some(obj) = msg.as_object() else {
            Reply { out: &mut self.out }.error(
                &Value::Null,
                -32600,
                "expected one JSON-RPC object",
                None,
            );
            return true;
        };
        let method = obj.get("method").and_then(Value::as_str);
        let Some(id) = obj.get("id") else {
            return false;
        };
        let Some(method) = method else {
            Reply { out: &mut self.out }.error(id, -32600, "missing method", None);
            return true;
        };
        let params = obj.get("params");
        let era = match requested_version(params) {
            None => Era::Legacy,
            Some(v) if v == STATELESS => Era::Stateless,
            Some(v) => {
                let mut data = Vec::new();
                let _ = write!(data, r#"{{"supported":{},"requested":"#, supported_json());
                json_str(&mut data, v);
                data.push(b'}');
                Reply { out: &mut self.out }.error(
                    id,
                    -32022,
                    "Unsupported protocol version",
                    Some(&data),
                );
                return true;
            }
        };
        self.body.clear();
        let outcome = match method {
            "initialize" => {
                self.initialize(params);
                Ok(())
            }
            "ping" => {
                self.body.extend_from_slice(b"{}");
                Ok(())
            }
            "server/discover" => {
                self.discover();
                Ok(())
            }
            "tools/list" => {
                self.body.extend_from_slice(TOOLS.as_bytes());
                Ok(())
            }
            "tools/call" => self.call(params),
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        if matches!(era, Era::Stateless) && self.body.last() == Some(&b'}') && self.body.len() > 2 {
            self.body.pop();
            self.body.extend_from_slice(br#","resultType":"complete"}"#);
        }
        let mut reply = Reply { out: &mut self.out };
        match outcome {
            Ok(()) => reply.result(id, &self.body),
            Err((code, message)) => reply.error(id, code, &message, None),
        }
        true
    }

    fn initialize(&mut self, params: Option<&Value>) {
        let asked = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(Value::as_str)
            .filter(|v| LEGACY.contains(v))
            .unwrap_or(LEGACY[0]);
        let _ = write!(
            self.body,
            r#"{{"protocolVersion":"{asked}","capabilities":{{"tools":{{}}}},"serverInfo":{{"name":"spawnck","version":"{}"}}}}"#,
            env!("CARGO_PKG_VERSION")
        );
    }

    fn discover(&mut self) {
        let _ = write!(
            self.body,
            r#"{{"supportedVersions":{},"capabilities":{{"tools":{{}}}},"_meta":{{"io.modelcontextprotocol/serverInfo":{{"name":"spawnck","version":"{}"}}}}}}"#,
            supported_json(),
            env!("CARGO_PKG_VERSION")
        );
    }

    fn call(&mut self, params: Option<&Value>) -> Result<(), (i32, String)> {
        let name = params
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .ok_or((-32602, "tools/call needs a tool name".to_string()))?;
        let empty = serde_json::Map::new();
        let args = params
            .and_then(|p| p.get("arguments"))
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        self.text.clear();
        let ran = match name {
            "check" => self.tool_check(args),
            "wait" => self.tool_wait(args),
            "top" => self.tool_top(args),
            other => return Err((-32602, format!("unknown tool: {other}"))),
        };
        let is_error = match ran {
            Ok(()) => false,
            Err(message) => {
                self.text.clear();
                self.text.extend_from_slice(message.as_bytes());
                true
            }
        };
        self.body
            .extend_from_slice(br#"{"content":[{"type":"text","text":"#);
        let text = std::str::from_utf8(&self.text).unwrap_or("");
        json_str(&mut self.body, text);
        let _ = write!(self.body, r#"}}],"isError":{is_error}}}"#);
        Ok(())
    }

    fn checker(&mut self, args: &serde_json::Map<String, Value>) -> Result<&mut Checker, String> {
        let profile = optional_str(args, "profile")?;
        if self.checker.is_none() {
            self.checker = Some(Checker::new(profile).map_err(describe)?);
        }
        let c = self.checker.as_mut().ok_or("no checker")?;
        c.use_profile(profile).map_err(describe)?;
        Ok(c)
    }

    fn tool_check(&mut self, args: &serde_json::Map<String, Value>) -> Result<(), String> {
        let needs = needs_arg(args)?;
        let lease = optional_int(args, "lease_s", 1, LEASE_MAX_S)?
            .map(|s| (TTL_ONLY, Duration::from_secs(s)));
        let (d, snap) = self
            .checker(args)?
            .decide(&needs, lease)
            .map_err(describe)?;
        decision_json(&mut self.text, &d, &snap, false);
        Ok(())
    }

    fn tool_wait(&mut self, args: &serde_json::Map<String, Value>) -> Result<(), String> {
        let needs = needs_arg(args)?;
        let secs = optional_int(args, "timeout_s", 1, WAIT_MAX_S)?.unwrap_or(WAIT_DEFAULT_S);
        let c = self.checker(args)?;
        let waited = wait_for_room(c, &needs, Some(Duration::from_secs(secs)), None, |_| {})
            .map_err(describe)?;
        let (d, snap, timed_out) = match waited {
            Waited::Go(d, s) | Waited::Never(d, s) => (d, s, false),
            Waited::TimedOut(d, s) => (d, s, true),
        };
        decision_json(&mut self.text, &d, &snap, timed_out);
        Ok(())
    }

    fn tool_top(&mut self, args: &serde_json::Map<String, Value>) -> Result<(), String> {
        let n = optional_int(args, "n", 1, TOP_MAX as u64)?.map_or(TOP_DEFAULT, |n| n as usize);
        let by_cpu = match optional_str(args, "by")? {
            None | Some("mem") => false,
            Some("cpu") => true,
            Some(other) => return Err(format!("by must be mem or cpu, not {other:?}")),
        };
        let rows = crate::top::sample(n, by_cpu, true);
        crate::top::write_json(&mut self.text, &rows, by_cpu, true);
        Ok(())
    }
}

fn requested_version(params: Option<&Value>) -> Option<&str> {
    params?.get("_meta")?.get(VERSION_META)?.as_str()
}

fn supported_json() -> String {
    let mut s = format!(r#"["{STATELESS}""#);
    for v in LEGACY {
        s.push_str(&format!(r#","{v}""#));
    }
    s.push(']');
    s
}

fn describe(f: Fail) -> String {
    match f {
        Fail::Usage(m) => m,
        Fail::Internal(m) => format!("internal error, treat as go: {m}"),
    }
}

fn needs_arg(args: &serde_json::Map<String, Value>) -> Result<Needs, String> {
    Ok(match optional_str(args, "needs")? {
        Some(spec) => parse_needs(spec)?,
        None => Needs::default(),
    })
}

fn optional_str<'a>(
    args: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn optional_int(
    args: &serde_json::Map<String, Value>,
    key: &str,
    min: u64,
    max: u64,
) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or_else(|| format!("{key} must be an integer from {min} to {max}")),
    }
}
