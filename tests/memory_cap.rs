mod common;

use common::*;

fn fill_leases(sb: &Sandbox, count: usize) {
    let roomy = sb.fake(ROOMY_8G);
    for _ in 0..count {
        let status = sb
            .faked(&["check", "--needs", "mem=1K", "--lease", "10m"], &roomy)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(0));
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn check_with_full_lease_table_and_every_signal() {
    let sb = Sandbox::new("mem-check");
    sb.config("[profile.default]\ngpu = true\n");
    fill_leases(&sb, spawnck::lease::MAX_LEASES);
    let f = run_measured(
        sb.cmd(&["check", "--needs", "mem=1G,cpu=1", "--json"]),
        None,
    );
    assert!(
        matches!(f.code, 0 | 69 | 75),
        "exit {}: {}",
        f.code,
        String::from_utf8_lossy(&f.stderr)
    );
    assert_under_cap("check", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn status_with_leases() {
    let sb = Sandbox::new("mem-status");
    fill_leases(&sb, 32);
    let f = run_measured(sb.cmd(&["status"]), None);
    assert_under_cap("status", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn wait_for_30s_in_a_forced_wait_state() {
    let sb = Sandbox::new("mem-wait");
    let tight = sb.fake(TIGHT);
    let f = run_measured(
        sb.faked(
            &["wait", "--needs", "mem=4G", "--timeout", "30s", "--json"],
            &tight,
        ),
        None,
    );
    assert_eq!(f.code, 75, "{}", String::from_utf8_lossy(&f.stderr));
    assert!(String::from_utf8_lossy(&f.stdout).contains("\"timed_out\":true"));
    assert_under_cap("wait", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn run_before_exec() {
    let sb = Sandbox::new("mem-run");
    let roomy = sb.fake(ROOMY_8G);
    let f = run_measured(
        sb.faked(&["run", "--needs", "mem=1G", "--", "true"], &roomy),
        None,
    );
    assert_eq!(f.code, 0, "{}", String::from_utf8_lossy(&f.stderr));
    assert_under_cap("run", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn top_group_over_the_full_process_list() {
    let sb = Sandbox::new("mem-top");
    let f = run_measured(sb.cmd(&["top", "--group", "-n", "20", "--json"]), None);
    assert_eq!(f.code, 0, "{}", String::from_utf8_lossy(&f.stderr));
    assert_under_cap("top --group", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn serve_ten_thousand_calls_and_an_oversized_line() {
    let sb = Sandbox::new("mem-serve");
    let roomy = sb.fake(ROOMY_8G);
    let mut input = Vec::with_capacity(2 << 20);
    input.extend_from_slice(br#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
    input.push(b'\n');
    for i in 1..=10_000u32 {
        let call = match i % 10 {
            0 if i % 1000 == 0 => r#"{"name":"top","arguments":{"n":20}}"#,
            0..=5 => r#"{"name":"check","arguments":{"needs":"mem=1G,cpu=1"}}"#,
            6 => r#"{"name":"check","arguments":{"needs":"mem=1K","lease_s":600}}"#,
            7 => r#"{"name":"wait","arguments":{"needs":"mem=1G","timeout_s":1}}"#,
            8 => r#"{"name":"check","arguments":{"needs":"bogus"}}"#,
            _ => r#"{"name":"nope","arguments":{}}"#,
        };
        input.extend_from_slice(
            format!(r#"{{"jsonrpc":"2.0","id":{i},"method":"tools/call","params":{call}}}"#)
                .as_bytes(),
        );
        input.push(b'\n');
        if i == 5_000 {
            input.extend(std::iter::repeat_n(b'x', 64 * 1024 + 10));
            input.push(b'\n');
        }
    }
    let f = run_measured(sb.faked(&["serve"], &roomy), Some(input));
    assert_eq!(f.code, 0, "{}", String::from_utf8_lossy(&f.stderr));
    let responses = f.stdout.iter().filter(|&&b| b == b'\n').count();
    assert_eq!(responses, 10_002);
    assert_under_cap("serve", &f);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn serve_with_every_wait_slot_busy() {
    let sb = Sandbox::new("mem-serve-waits");
    let tight = sb.fake(TIGHT);
    let mut input = Vec::new();
    for i in 1..=17u32 {
        input.extend_from_slice(
            format!(r#"{{"jsonrpc":"2.0","id":{i},"method":"tools/call","params":{{"name":"wait","arguments":{{"needs":"mem=4G","timeout_s":2}}}}}}"#)
                .as_bytes(),
        );
        input.push(b'\n');
    }
    let f = run_measured(sb.faked(&["serve"], &tight), Some(input));
    assert_eq!(f.code, 0, "{}", String::from_utf8_lossy(&f.stderr));
    let text = String::from_utf8(f.stdout.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 17);
    assert!(
        lines[0].contains(r#""id":17"#) && lines[0].contains("too many waits"),
        "{}",
        lines[0]
    );
    assert_under_cap("serve with 16 waits", &f);
}
