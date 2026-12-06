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
