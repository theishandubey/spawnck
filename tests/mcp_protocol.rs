mod common;

use common::*;
use serde_json::{json, Value};

fn session(sb: &Sandbox, lines: &[String]) -> Vec<Value> {
    let roomy = sb.fake(ROOMY_8G);
    let mut input = lines.join("\n").into_bytes();
    input.push(b'\n');
    let f = run_measured(sb.faked(&["serve"], &roomy), Some(input));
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
    assert_eq!(names, ["check", "wait", "top"]);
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
