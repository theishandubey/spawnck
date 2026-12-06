mod common;

use common::*;
use serde_json::{json, Value};

fn session(sb: &Sandbox, lines: &[String]) -> Vec<Value> {
    session_on(sb, ROOMY_8G, lines)
}

fn session_on(sb: &Sandbox, snapshot: &str, lines: &[String]) -> Vec<Value> {
    let snapshot = sb.fake(snapshot);
    let mut input = lines.join("\n").into_bytes();
    input.push(b'\n');
    let f = run_measured(sb.faked(&["serve"], &snapshot), Some(input));
    assert_eq!(f.code, 0, "{}", String::from_utf8_lossy(&f.stderr));
    String::from_utf8(f.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("every stdout line is JSON"))
        .collect()
}

fn req(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string()
}

fn tool_json(resp: &Value) -> Value {
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

#[test]
fn scripted_legacy_session() {
    let sb = Sandbox::new("mcp");
    let oversized = format!("{{\"pad\":\"{}\"}}", "x".repeat(70_000));
    let out = session(
        &sb,
        &[
            req(
                1,
                "initialize",
                json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}),
            ),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
            req(2, "tools/list", json!({})),
            req(
                3,
                "tools/call",
                json!({"name":"check","arguments":{"needs":"mem=2G","lease_s":30}}),
            ),
            req(
                4,
                "tools/call",
                json!({"name":"wait","arguments":{"needs":"mem=1G","timeout_s":5}}),
            ),
            req(
                5,
                "tools/call",
                json!({"name":"top","arguments":{"n":3,"by":"cpu"}}),
            ),
            req(6, "ping", json!({})),
            req(7, "resources/list", json!({})),
            oversized,
            req(
                8,
                "tools/call",
                json!({"name":"check","arguments":{"needs":"ram=2G"}}),
            ),
            req(9, "tools/call", json!({"name":"nope","arguments":{}})),
            "{not json".to_string(),
            req(10, "initialize", json!({"protocolVersion":"2024-01-01"})),
        ],
    );
    assert_eq!(out.len(), 12, "{out:#?}");
    assert_eq!(out[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(out[0]["result"]["capabilities"], json!({"tools":{}}));
    let names: Vec<&str> = out[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["check", "wait", "top", "release"]);
    let check = tool_json(&out[2]);
    assert_eq!(
        (check["v"].as_str(), check["fits"].as_u64()),
        (Some("go"), Some(3))
    );
    let wait = tool_json(&out[3]);
    assert_eq!(wait["v"], "go");
    assert!(wait.get("timed_out").is_none());
    let top = tool_json(&out[4]);
    assert_eq!(top["by"], "cpu");
    assert!(top["procs"].as_array().unwrap().len() <= 3);
    assert_eq!(out[5]["result"], json!({}));
    assert_eq!(out[6]["error"]["code"], -32601);
    assert_eq!(out[7]["error"]["code"], -32600);
    assert_eq!(out[7]["id"], Value::Null);
    assert_eq!(out[8]["result"]["isError"], true);
    assert!(out[8]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("unknown resource"));
    assert_eq!(out[9]["error"]["code"], -32602);
    assert_eq!(out[10]["error"]["code"], -32700);
    assert_eq!(out[11]["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn stateless_requests_and_version_errors() {
    let sb = Sandbox::new("mcp-2026");
    let meta = |v: &str| json!({"io.modelcontextprotocol/protocolVersion": v, "io.modelcontextprotocol/clientCapabilities": {}});
    let out = session(
        &sb,
        &[
            req(1, "server/discover", json!({"_meta": meta("2026-07-28")})),
            req(
                2,
                "tools/call",
                json!({"name":"check","arguments":{},"_meta": meta("2026-07-28")}),
            ),
            req(3, "tools/list", json!({"_meta": meta("1900-01-01")})),
        ],
    );
    let d = &out[0]["result"];
    assert_eq!(d["resultType"], "complete");
    assert_eq!(d["supportedVersions"][0], "2026-07-28");
    assert_eq!(
        d["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "spawnck"
    );
    assert_eq!(out[1]["result"]["resultType"], "complete");
    assert_eq!(tool_json(&out[1])["v"], "go");
    assert_eq!(out[2]["error"]["code"], -32022);
    assert_eq!(out[2]["error"]["data"]["requested"], "1900-01-01");
}

#[test]
fn wait_times_out_with_timed_out_true() {
    let sb = Sandbox::new("mcp-wait");
    let tight = sb.fake(TIGHT);
    let line = req(
        1,
        "tools/call",
        json!({"name":"wait","arguments":{"needs":"mem=4G","timeout_s":1}}),
    );
    let f = run_measured(
        sb.faked(&["serve"], &tight),
        Some(format!("{line}\n").into_bytes()),
    );
    let resp: Value =
        serde_json::from_slice(f.stdout.split(|&b| b == b'\n').next().unwrap()).unwrap();
    let body = tool_json(&resp);
    assert_eq!(
        (body["v"].as_str(), body["timed_out"].as_bool()),
        (Some("wait"), Some(true))
    );
}

#[test]
fn tool_definitions_fit_the_token_budget() {
    let tools: Value = serde_json::from_str(spawnck::mcp::TOOLS).unwrap();
    let bytes = serde_json::to_string(&tools).unwrap().len();
    assert!(
        bytes <= 1200,
        "tools/list is {bytes} bytes; keep it at or under 1200 (about 300 tokens)"
    );
    for t in tools["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].as_str().unwrap().len() > 20);
    }
}

fn call(id: u64, tool: &str, arguments: Value) -> String {
    req(id, "tools/call", json!({"name":tool,"arguments":arguments}))
}

#[test]
fn a_long_wait_does_not_hold_up_other_requests() {
    let sb = Sandbox::new("mcp-concurrent");
    let started = std::time::Instant::now();
    let out = session_on(
        &sb,
        TIGHT,
        &[
            call(1, "wait", json!({"needs":"mem=4G","timeout_s":2})),
            call(2, "check", json!({"needs":"mem=4G"})),
            req(3, "ping", json!({})),
        ],
    );
    let ids: Vec<u64> = out.iter().map(|r| r["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [2, 3, 1]);
    assert_eq!(tool_json(&out[2])["timed_out"], true);
    assert!(started.elapsed() >= std::time::Duration::from_secs(2));
}

#[test]
fn a_cancelled_wait_ends_without_a_reply() {
    let sb = Sandbox::new("mcp-cancel");
    let started = std::time::Instant::now();
    let out = session_on(
        &sb,
        TIGHT,
        &[
            call(1, "wait", json!({"needs":"mem=4G","timeout_s":60})),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}})
                .to_string(),
            req(2, "ping", json!({})),
        ],
    );
    let ids: Vec<u64> = out.iter().map(|r| r["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [2]);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn arguments_that_are_not_understood_are_tool_errors() {
    let sb = Sandbox::new("mcp-args");
    let out = session(
        &sb,
        &[
            req(
                1,
                "tools/call",
                json!({"name":"check","arguments":"mem=64G"}),
            ),
            call(2, "check", json!({"need":"mem=64G"})),
            req(3, "tools/call", json!({"name":"check"})),
        ],
    );
    assert_eq!(out[0]["result"]["isError"], true);
    assert_eq!(out[1]["result"]["isError"], true);
    let text = out[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"need\""), "{text}");
    assert_eq!(out[2]["result"]["isError"], false);
}

#[test]
fn small_protocol_edges() {
    let sb = Sandbox::new("mcp-edges");
    let stateless = json!({"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}});
    let mut exact = req(3, "ping", json!({"pad":""}));
    let pad = 64 * 1024 - exact.len();
    exact = req(3, "ping", json!({"pad":"x".repeat(pad)}));
    assert_eq!(exact.len(), 64 * 1024);
    let out = session(
        &sb,
        &[
            req(1, "ping", stateless),
            json!({"jsonrpc":"2.0","id":7,"result":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":8,"error":{"code":-1,"message":"x"}}).to_string(),
            exact,
        ],
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0]["result"], json!({"resultType":"complete"}));
    assert_eq!(
        (out[1]["id"].as_u64(), out[1]["result"].clone()),
        (Some(3), json!({}))
    );
}

#[test]
fn config_edits_apply_to_a_running_server() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let sb = Sandbox::new("mcp-reload");
    let roomy = sb.fake(ROOMY_8G);
    let mut child = sb
        .faked(&["serve"], &roomy)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: u64| -> Value {
        writeln!(stdin, "{}", call(id, "check", json!({}))).unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        tool_json(&serde_json::from_str(&line).unwrap())
    };
    assert_eq!(ask(1)["v"], "go");
    sb.config("[profile.default]\nmem_avail_warn = \"10G\"\nmem_avail_crit = \"9G\"\n");
    assert_eq!(ask(2)["v"], "deny");
    drop(ask);
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_check_lease_can_be_released_over_mcp() {
    let sb = Sandbox::new("mcprelease");
    let first = session(
        &sb,
        &[call(1, "check", json!({"needs":"mem=7G","lease_s":3600}))],
    );
    let lease = tool_json(&first[0])["lease"].clone();
    let id = lease["id"].as_str().unwrap().to_owned();
    assert!(lease["ttl_s"].as_f64().unwrap() <= 600.0, "{lease}");

    let out = session(
        &sb,
        &[
            call(2, "check", json!({"needs":"mem=7G"})),
            call(3, "release", json!({"lease":id})),
            call(4, "check", json!({"needs":"mem=7G"})),
            call(5, "release", json!({"lease":id})),
            call(6, "release", json!({})),
            call(7, "release", json!({"lease":"xyz"})),
        ],
    );
    assert_eq!(tool_json(&out[0])["v"], "wait");
    assert_eq!(tool_json(&out[1]), json!({"released":true}));
    assert_eq!(tool_json(&out[2])["v"], "go");
    assert_eq!(tool_json(&out[3]), json!({"released":false}));
    for r in &out[4..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
}
