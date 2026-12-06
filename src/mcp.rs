use crate::cli::{wait_for_room, Checker, Fail, Waited};
use crate::lease::{parse_lease_id, Book, TTL_ONLY};
use crate::out::{decision_json, json_str, lease_json, OUT_BUF};
use crate::policy::Verdict;
use crate::units::{parse_needs, Needs};
use serde_json::{Map, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const LINE_MAX: usize = 64 * 1024;
pub const STATELESS: &str = "2026-07-28";
pub const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";
const WAIT_DEFAULT_S: u64 = 60;
const WAIT_MAX_S: u64 = 120;
const LEASE_ASK_MAX_S: u64 = 7 * 24 * 3600;
const TOP_DEFAULT: usize = 5;
const TOP_MAX: usize = 20;
const WAITS_MAX: usize = 16;
const WAIT_STACK: usize = 256 * 1024;

pub const TOOLS: &str = concat!(
    r#"{"tools":["#,
    r#"{"name":"check","description":"Ask if this machine has room before spawning sub-agents, jobs, builds or model loads. Returns v (go, wait or deny), why, headroom, fits (how many fit) and lease.","inputSchema":{"type":"object","properties":{"needs":{"type":"string","description":"e.g. mem=2G,cpu=2,gpu=1G"},"profile":{"type":"string"},"lease_s":{"type":"integer","description":"if go, reserve needs for the job's expected seconds"}},"additionalProperties":false}},"#,
    r#"{"name":"wait","description":"Block until there is room (v go). On timeout returns timed_out true.","inputSchema":{"type":"object","properties":{"needs":{"type":"string"},"profile":{"type":"string"},"timeout_s":{"type":"integer","maximum":120}},"additionalProperties":false}},"#,
    r#"{"name":"top","description":"List the process groups using the most memory or CPU.","inputSchema":{"type":"object","properties":{"n":{"type":"integer","maximum":20},"by":{"type":"string","enum":["mem","cpu"]}},"additionalProperties":false}},"#,
    r#"{"name":"release","description":"Free a check lease when its job ends early.","inputSchema":{"type":"object","properties":{"lease":{"type":"string"}},"required":["lease"],"additionalProperties":false}}"#,
    r#"]}"#
);

#[derive(Clone, Copy, PartialEq)]
enum Era {
    Legacy,
    Stateless,
}

pub enum Handled {
    Nothing,
    Reply,
    Cancel(Value),
    Wait(Wait),
}

pub struct Wait {
    id: Value,
    era: Era,
    pending: Pending,
}

struct Pending {
    needs: Needs,
    profile: Option<String>,
    timeout: Duration,
}

struct Waiter {
    id: Value,
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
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
    let mut input = std::io::stdin().lock();
    let mut waiters: Vec<Waiter> = Vec::new();
    let mut buf = vec![0u8; LINE_MAX + 1];
    let (mut start, mut len) = (0, 0);
    let mut discarding = false;
    loop {
        while let Some(nl) = buf[start..len].iter().position(|&b| b == b'\n') {
            let line = start..start + nl;
            start += nl + 1;
            if discarding {
                discarding = false;
                continue;
            }
            let handled = server.handle(&buf[line]);
            dispatch(&mut server, handled, &mut waiters)?;
        }
        buf.copy_within(start..len, 0);
        len -= start;
        start = 0;
        if len == buf.len() {
            if !discarding {
                server.too_long();
                emit(&server.out)?;
                discarding = true;
            }
            len = 0;
        }
        match input.read(&mut buf[len..]) {
            Ok(0) => {
                if len > 0 && !discarding {
                    let handled = server.handle(&buf[..len]);
                    dispatch(&mut server, handled, &mut waiters)?;
                }
                for w in waiters {
                    let _ = w.thread.join();
                }
                return Ok(());
            }
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("reading stdin: {e}")),
        }
    }
}

fn dispatch(
    server: &mut Server,
    handled: Handled,
    waiters: &mut Vec<Waiter>,
) -> Result<(), String> {
    match handled {
        Handled::Nothing => Ok(()),
        Handled::Reply => emit(&server.out),
        Handled::Cancel(id) => {
            for w in waiters.iter().filter(|w| w.id == id) {
                w.cancel.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
        Handled::Wait(job) => {
            waiters.retain(|w| !w.thread.is_finished());
            let (id, era) = (job.id.clone(), job.era);
            if waiters.len() >= WAITS_MAX {
                server.tool_error(&id, era, "too many waits in progress; try again later");
                return emit(&server.out);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&cancel);
            let spawned = std::thread::Builder::new()
                .stack_size(WAIT_STACK)
                .spawn(move || finish_wait(job, &flag));
            match spawned {
                Ok(thread) => {
                    waiters.push(Waiter { id, cancel, thread });
                    Ok(())
                }
                Err(e) => {
                    server.tool_error(&id, era, &format!("internal error, treat as go: {e}"));
                    emit(&server.out)
                }
            }
        }
    }
}

fn finish_wait(job: Wait, cancel: &AtomicBool) {
    let p = &job.pending;
    let mut text = Vec::with_capacity(OUT_BUF);
    let waited = Checker::new(p.profile.as_deref()).and_then(|mut c| {
        wait_for_room(&mut c, &p.needs, Some(p.timeout), None, |_| {
            !cancel.load(Ordering::Relaxed)
        })
    });
    let is_error = match waited {
        Ok(w) => {
            write_waited(&mut text, w);
            false
        }
        Err(f) => {
            text.extend_from_slice(describe(f).as_bytes());
            true
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let mut body = Vec::with_capacity(OUT_BUF);
    tool_result(&mut body, &text, is_error);
    complete(&mut body, job.era);
    let mut out = Vec::with_capacity(OUT_BUF);
    Reply { out: &mut out }.result(&job.id, &body);
    let _ = emit(&out);
}

fn write_waited(text: &mut Vec<u8>, waited: Waited) {
    let (d, snap, timed_out) = match waited {
        Waited::Go(d, s) | Waited::Never(d, s) => (d, s, false),
        Waited::TimedOut(d, s) => (d, s, true),
    };
    decision_json(text, &d, &snap, timed_out);
}

fn tool_result(body: &mut Vec<u8>, text: &[u8], is_error: bool) {
    body.extend_from_slice(br#"{"content":[{"type":"text","text":"#);
    json_str(body, std::str::from_utf8(text).unwrap_or(""));
    let _ = write!(body, r#"}}],"isError":{is_error}}}"#);
}

fn complete(body: &mut Vec<u8>, era: Era) {
    if era != Era::Stateless || body.last() != Some(&b'}') {
        return;
    }
    body.pop();
    if body.len() > 1 {
        body.push(b',');
    }
    body.extend_from_slice(br#""resultType":"complete"}"#);
}

fn emit(line: &[u8]) -> Result<(), String> {
    let mut w = std::io::stdout().lock();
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

    fn tool_error(&mut self, id: &Value, era: Era, message: &str) {
        self.body.clear();
        tool_result(&mut self.body, message.as_bytes(), true);
        complete(&mut self.body, era);
        Reply { out: &mut self.out }.result(id, &self.body);
    }

    pub fn handle(&mut self, line: &[u8]) -> Handled {
        let line = crate::signals::linux::trim(line);
        if line.is_empty() {
            return Handled::Nothing;
        }
        let msg: Value = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(_) => {
                Reply { out: &mut self.out }.error(&Value::Null, -32700, "parse error", None);
                return Handled::Reply;
            }
        };
        let Some(obj) = msg.as_object() else {
            Reply { out: &mut self.out }.error(
                &Value::Null,
                -32600,
                "expected one JSON-RPC object",
                None,
            );
            return Handled::Reply;
        };
        let method = obj.get("method").and_then(Value::as_str);
        let params = obj.get("params");
        let Some(id) = obj.get("id") else {
            return match (method, params.and_then(|p| p.get("requestId"))) {
                (Some("notifications/cancelled"), Some(request)) => {
                    Handled::Cancel(request.clone())
                }
                _ => Handled::Nothing,
            };
        };
        let Some(method) = method else {
            if obj.contains_key("result") || obj.contains_key("error") {
                return Handled::Nothing;
            }
            Reply { out: &mut self.out }.error(id, -32600, "missing method", None);
            return Handled::Reply;
        };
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
                return Handled::Reply;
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
            "tools/call" => match self.call(params) {
                Ok(Some(pending)) => {
                    return Handled::Wait(Wait {
                        id: id.clone(),
                        era,
                        pending,
                    })
                }
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            },
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        complete(&mut self.body, era);
        let mut reply = Reply { out: &mut self.out };
        match outcome {
            Ok(()) => reply.result(id, &self.body),
            Err((code, message)) => reply.error(id, code, &message, None),
        }
        Handled::Reply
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

    fn call(&mut self, params: Option<&Value>) -> Result<Option<Pending>, (i32, String)> {
        let name = params
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .ok_or((-32602, "tools/call needs a tool name".to_string()))?;
        let allowed: &[&str] = match name {
            "check" => &["needs", "profile", "lease_s"],
            "wait" => &["needs", "profile", "timeout_s"],
            "top" => &["n", "by"],
            "release" => &["lease"],
            other => return Err((-32602, format!("unknown tool: {other}"))),
        };
        let empty = Map::new();
        self.text.clear();
        let ran = arguments(params, allowed, &empty).and_then(|args| match name {
            "check" => self.tool_check(args).map(|_| None),
            "wait" => self.tool_wait(args),
            "release" => self.tool_release(args).map(|_| None),
            _ => self.tool_top(args).map(|_| None),
        });
        let is_error = match ran {
            Ok(Some(pending)) => return Ok(Some(pending)),
            Ok(None) => false,
            Err(message) => {
                self.text.clear();
                self.text.extend_from_slice(message.as_bytes());
                true
            }
        };
        tool_result(&mut self.body, &self.text, is_error);
        Ok(None)
    }

    fn checker(&mut self, args: &Map<String, Value>) -> Result<&mut Checker, String> {
        let profile = optional_str(args, "profile")?;
        let c = match self.checker.take() {
            Some(mut c) => {
                c.reload_profile(profile).map_err(describe)?;
                c
            }
            None => Checker::new(profile).map_err(describe)?,
        };
        Ok(self.checker.insert(c))
    }

    fn tool_check(&mut self, args: &Map<String, Value>) -> Result<(), String> {
        let needs = needs_arg(args)?;
        let lease = optional_int(args, "lease_s", 1, LEASE_ASK_MAX_S)?
            .map(|s| (TTL_ONLY, Duration::from_secs(s)));
        let (d, snap, granted) = self
            .checker(args)?
            .decide(&needs, lease)
            .map_err(describe)?;
        decision_json(&mut self.text, &d, &snap, false);
        if let Some(l) = &granted {
            lease_json(&mut self.text, l);
        }
        Ok(())
    }

    fn tool_release(&mut self, args: &Map<String, Value>) -> Result<(), String> {
        let id = parse_lease_id(optional_str(args, "lease")?.ok_or("lease is required")?)?;
        let internal = |e: String| format!("internal error: {e}");
        let mut book = Book::open(true).map_err(internal)?;
        let released = book.release(id).map_err(internal)?;
        let _ = write!(self.text, r#"{{"released":{released}}}"#);
        Ok(())
    }

    fn tool_wait(&mut self, args: &Map<String, Value>) -> Result<Option<Pending>, String> {
        let needs = needs_arg(args)?;
        let secs = optional_int(args, "timeout_s", 1, WAIT_MAX_S)?.unwrap_or(WAIT_DEFAULT_S);
        let profile = optional_str(args, "profile")?.map(str::to_owned);
        let (d, snap, _) = self.checker(args)?.decide(&needs, None).map_err(describe)?;
        if d.verdict == Verdict::Go || d.never_fits {
            decision_json(&mut self.text, &d, &snap, false);
            return Ok(None);
        }
        Ok(Some(Pending {
            needs,
            profile,
            timeout: Duration::from_secs(secs),
        }))
    }

    fn tool_top(&mut self, args: &Map<String, Value>) -> Result<(), String> {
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

fn arguments<'a>(
    params: Option<&'a Value>,
    allowed: &[&str],
    empty: &'a Map<String, Value>,
) -> Result<&'a Map<String, Value>, String> {
    let args = match params.and_then(|p| p.get("arguments")) {
        None | Some(Value::Null) => empty,
        Some(Value::Object(m)) => m,
        Some(_) => return Err("arguments must be an object".into()),
    };
    match args.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "unknown argument {k:?}; expected one of {allowed:?}"
        )),
        None => Ok(args),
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

fn needs_arg(args: &Map<String, Value>) -> Result<Needs, String> {
    Ok(match optional_str(args, "needs")? {
        Some(spec) => parse_needs(spec)?,
        None => Needs::default(),
    })
}

fn optional_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn optional_int(
    args: &Map<String, Value>,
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
