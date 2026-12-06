mod common;

use common::*;
use std::process::Stdio;

#[test]
fn twenty_simultaneous_leases_never_overbook() {
    let sb = Sandbox::new("race");
    let roomy = sb.fake(ROOMY_8G);
    let children: Vec<_> = (0..20)
        .map(|_| {
            sb.faked(
                &["check", "--needs", "mem=1G", "--lease", "30s", "--json"],
                &roomy,
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
        })
        .collect();
    let codes: Vec<i32> = children
        .into_iter()
        .map(|mut c| c.wait().unwrap().code().unwrap())
        .collect();
    let go = codes.iter().filter(|&&c| c == 0).count();
    let wait = codes.iter().filter(|&&c| c == 75).count();
    assert_eq!(
        go, 7,
        "8G total minus the 1G reserve fits seven 1G jobs: {codes:?}"
    );
    assert_eq!(go + wait, 20, "{codes:?}");

    let status = sb.faked(&["status"], &roomy).output().unwrap();
    let text = String::from_utf8_lossy(&status.stdout);
    assert!(
        text.contains("leases    7 active, holding mem 7G"),
        "{text}"
    );
}

#[test]
fn leases_expire_at_their_ttl() {
    let sb = Sandbox::new("ttl");
    let roomy = sb.fake(ROOMY_8G);
    let take = |ttl: &str| {
        sb.faked(&["check", "--needs", "mem=7G", "--lease", ttl], &roomy)
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(take("300ms"), Some(0));
    assert_eq!(take("300ms"), Some(75));
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(take("300ms"), Some(0));
}

#[test]
fn a_check_lease_outlives_its_caller_until_the_ttl() {
    let sb = Sandbox::new("ttl-only");
    let roomy = sb.fake(ROOMY_8G);
    let shell = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{} check --needs mem=7G --lease 30s", bin()))
        .env("SPAWNCK_SNAPSHOT", &roomy)
        .env("XDG_RUNTIME_DIR", sb.dir.join("run"))
        .env("TMPDIR", sb.dir.join("run"))
        .env("XDG_CONFIG_HOME", sb.dir.join("config"))
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(shell.success());
    let after = sb
        .faked(&["check", "--needs", "mem=7G"], &roomy)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(after.code(), Some(75), "the lease must hold after sh exits");
}

#[test]
fn refuses_a_lease_directory_it_does_not_own_privately() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new("unsafe-dir");
    let roomy = sb.fake(ROOMY_8G);
    let uid = unsafe { libc::getuid() };
    let dir = if cfg!(target_os = "linux") {
        sb.dir.join("run/spawnck")
    } else {
        sb.dir.join(format!("run/spawnck-{uid}"))
    };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    let victim = sb.dir.join("victim");
    std::fs::write(&victim, "keep me").unwrap();
    std::os::unix::fs::symlink(&victim, dir.join("leases")).unwrap();
    let out = sb
        .faked(&["check", "--needs", "mem=1G", "--lease", "30s"], &roomy)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(70),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let out = sb
        .faked(&["check", "--needs", "mem=1G", "--lease", "30s"], &roomy)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(70),
        "a symlinked lease file must not be followed"
    );
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
}

#[test]
fn a_lease_ends_when_its_process_dies() {
    let sb = Sandbox::new("pid");
    let roomy = sb.fake(ROOMY_8G);
    let held = sb
        .faked(&["run", "--needs", "mem=7G", "--", "sleep", "1"], &roomy)
        .spawn()
        .unwrap();
    let leased = || {
        let out = sb.faked(&["status"], &roomy).output().unwrap().stdout;
        String::from_utf8(out)
            .unwrap()
            .contains("leases    1 active")
    };
    let started = std::time::Instant::now();
    while !leased() {
        assert!(started.elapsed().as_secs() < 5, "run never took its lease");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let busy = sb
        .faked(&["check", "--needs", "mem=7G"], &roomy)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(busy.code(), Some(75), "run's lease should hold the memory");
    let mut held = held;
    assert!(held.wait().unwrap().success());
    let free = sb
        .faked(&["check", "--needs", "mem=7G"], &roomy)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(
        free.code(),
        Some(0),
        "the lease should end with the process"
    );
}

#[test]
fn a_full_book_keeps_large_reservations_over_tiny_ones() {
    let sb = Sandbox::new("full-book");
    let roomy = sb.fake(ROOMY_8G);
    let take = |mem: &str, ttl: &str| {
        sb.faked(&["check", "--needs", mem, "--lease", ttl], &roomy)
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .code()
    };
    for _ in 0..260 {
        assert_eq!(take("mem=1K", "10m"), Some(0));
    }
    for _ in 0..6 {
        assert_eq!(take("mem=1G", "30s"), Some(0));
    }
    let status = sb.faked(&["status"], &roomy).output().unwrap();
    let text = String::from_utf8(status.stdout).unwrap();
    let leases = text.lines().find(|l| l.starts_with("leases")).unwrap();
    assert!(leases.contains("256 active, holding mem 6G"), "{leases}");
    assert_eq!(take("mem=1G", "30s"), Some(75), "only 1G of room is left");
}

#[test]
fn status_json_reports_signals_and_leases() {
    let sb = Sandbox::new("status-json");
    let roomy = sb.fake(ROOMY_8G);
    let took = sb
        .faked(&["check", "--needs", "mem=2G", "--lease", "30s"], &roomy)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(took.code(), Some(0));
    let out = sb.faked(&["status", "--json"], &roomy).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["v"], "go");
    assert_eq!(v["profile"], "default");
    assert_eq!(v["leases"]["active"], 1);
    assert_eq!(v["leases"]["mem"], "2G");
    let names: Vec<&str> = v["signals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["mem_avail", "load"]);
}

fn lease_of(stdout: &[u8]) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_slice(stdout).unwrap();
    v["lease"].clone()
}

#[test]
fn a_lease_released_early_frees_its_room() {
    let sb = Sandbox::new("release");
    let roomy = sb.fake(ROOMY_8G);
    let take = || {
        sb.faked(
            &["check", "--needs", "mem=7G", "--lease", "10m", "--json"],
            &roomy,
        )
        .output()
        .unwrap()
    };
    let first = take();
    assert_eq!(first.status.code(), Some(0));
    let id = lease_of(&first.stdout)["id"].as_str().unwrap().to_owned();
    assert_eq!(take().status.code(), Some(75));

    let release = |id: &str| sb.faked(&["release", id], &roomy).output().unwrap();
    let freed = release(&id);
    assert_eq!(freed.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&freed.stdout),
        format!("{id} released\n")
    );
    let again = release(&id);
    assert!(String::from_utf8_lossy(&again.stdout).contains("not held"));
    assert_eq!(release("not-hex").status.code(), Some(64));

    assert_eq!(take().status.code(), Some(0));
}

#[test]
fn lease_max_caps_a_long_lease() {
    let sb = Sandbox::new("leasemax");
    sb.config("[profile.default]\nlease_max = \"90s\"\n");
    let roomy = sb.fake(ROOMY_8G);
    let out = sb
        .faked(
            &["check", "--needs", "mem=1G", "--lease", "6h", "--json"],
            &roomy,
        )
        .output()
        .unwrap();
    let ttl = lease_of(&out.stdout)["ttl_s"].as_f64().unwrap();
    assert!((89.0..=90.0).contains(&ttl), "{ttl}");
    let human = sb
        .faked(&["check", "--needs", "mem=1G", "--lease", "20s"], &roomy)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&human.stdout).contains(" for 20s"));
}

#[test]
fn no_lease_is_reported_without_needs_or_on_wait() {
    let sb = Sandbox::new("nolease");
    let roomy = sb.fake(ROOMY_8G);
    let json = |args: &[&str]| lease_of(&sb.faked(args, &roomy).output().unwrap().stdout);
    assert!(json(&["check", "--lease", "30s", "--json"]).is_null());
    assert!(json(&["check", "--needs", "mem=1G", "--json"]).is_null());
    assert!(json(&["check", "--needs", "mem=9G", "--lease", "30s", "--json"]).is_null());
}

#[test]
fn run_holds_its_lease_for_the_given_time() {
    let sb = Sandbox::new("runlease");
    let roomy = sb.fake(ROOMY_8G);
    let out = sb
        .faked(
            &[
                "run",
                "--needs",
                "mem=1G",
                "--lease",
                "5m",
                "--",
                bin(),
                "status",
                "--json",
            ],
            &roomy,
        )
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["leases"]["active"], 1, "{v}");
    let human = sb
        .faked(
            &[
                "run",
                "--needs",
                "mem=1G",
                "--lease",
                "5m",
                "--",
                bin(),
                "status",
            ],
            &roomy,
        )
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(
        text.contains("299s left") || text.contains("300s left"),
        "{text}"
    );
}

#[test]
fn a_zero_lease_or_a_malformed_id_is_a_usage_error() {
    let sb = Sandbox::new("leasebad");
    let roomy = sb.fake(ROOMY_8G);
    let code = |args: &[&str]| sb.faked(args, &roomy).output().unwrap().status.code();
    assert_eq!(
        code(&["check", "--needs", "mem=1G", "--lease", "0s"]),
        Some(64)
    );
    assert_eq!(
        code(&["run", "--needs", "mem=1G", "--lease", "0ms", "--", "true"]),
        Some(64)
    );
    for bad in ["+1f", "", "12345678901234567", "x1"] {
        assert_eq!(code(&["release", bad]), Some(64), "{bad:?}");
    }
    let status = sb.faked(&["status", "--json"], &roomy).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(v["lease_max_s"], 600);
}
