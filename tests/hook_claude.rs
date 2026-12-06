mod common;

use common::{Sandbox, CRITICAL, ROOMY_8G};
use std::io::Write;
use std::process::{Command, Stdio};

fn recipe_args() -> Vec<String> {
    let doc = include_str!("../hooks/claude-code.md");
    let line = doc
        .lines()
        .find(|l| l.contains("\"command\": \"spawnck "))
        .expect("the recipe names a spawnck command");
    let start = line.find("spawnck ").unwrap() + "spawnck ".len();
    let rest = &line[start..];
    rest[..rest.find('"').unwrap()]
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

struct Reply {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn hook(sb: &Sandbox, snapshot: &str, stdin: &[u8]) -> Reply {
    let args = recipe_args();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut cmd: Command = sb.faked(&args, &sb.fake(snapshot));
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(stdin)
        .expect("the hook reads all of its input");
    drop(pipe);
    let out = child.wait_with_output().unwrap();
    Reply {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

fn tool_call() -> Vec<u8> {
    let prompt = "x".repeat(1 << 20);
    format!(r#"{{"hook_event_name":"PreToolUse","tool_name":"Agent","tool_input":{{"prompt":"{prompt}"}}}}"#)
        .into_bytes()
}

#[test]
fn critical_pressure_blocks_the_spawn_with_a_reason() {
    let sb = Sandbox::new("hook-deny");
    let r = hook(&sb, CRITICAL, &tool_call());
    assert_eq!(r.code, Some(2));
    assert!(r.stdout.is_empty(), "{}", r.stdout);
    assert!(r.stderr.starts_with("spawnck: deny ("), "{}", r.stderr);
    assert!(r.stderr.contains("without sub-agents"), "{}", r.stderr);
}

#[test]
fn room_lets_the_spawn_through_silently() {
    let sb = Sandbox::new("hook-go");
    let r = hook(&sb, ROOMY_8G, &tool_call());
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(r.stdout.is_empty() && r.stderr.is_empty());
}

#[test]
fn a_bad_profile_fails_open() {
    let sb = Sandbox::new("hook-config");
    sb.config("[profile.agents]\nmem_avail_warn = \"lots\"\n");
    let r = hook(&sb, CRITICAL, b"{}");
    assert_eq!(r.code, Some(64));
}
