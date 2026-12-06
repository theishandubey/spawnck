use spawnck::top::{classify, printable_name, rank, root_of, Kind, Proc};
use std::time::Duration;

fn p(pid: u32, ppid: u32, comm: &str, rss_m: u64, cpu_ms: u64) -> Proc {
    Proc {
        pid,
        ppid,
        kind: classify(comm.as_bytes()),
        rss: rss_m << 20,
        cpu_ns: cpu_ms * 1_000_000,
    }
}

fn mac_terminal() -> Vec<Proc> {
    vec![
        p(1, 0, "launchd", 10, 0),
        p(300, 1, "Rex", 70, 0),
        p(310, 300, "login", 1, 0),
        p(320, 310, "zsh", 2, 0),
        p(400, 320, "claude", 600, 100),
        p(410, 400, "zsh", 3, 0),
        p(420, 410, "node", 900, 300),
        p(430, 400, "zsh", 3, 0),
        p(440, 430, "cargo", 50, 50),
        p(500, 1, "Google Chrome", 400, 0),
        p(510, 500, "Google Chrome He", 300, 20),
    ]
}

#[test]
fn shells_and_boundaries() {
    assert_eq!(classify(b"-zsh"), Kind::Shell);
    assert_eq!(classify(b"/bin/bash"), Kind::Shell);
    assert_eq!(classify(b"sshd-session"), Kind::Boundary);
    assert_eq!(classify(b"tmux: server"), Kind::Boundary);
    assert_eq!(classify(b"containerd-shim"), Kind::Boundary);
    assert_eq!(classify(b"node"), Kind::Other);
}

#[test]
fn agent_children_fold_under_the_agent() {
    let mut t = mac_terminal();
    t.sort_by_key(|p| p.pid);
    let root = |pid: u32| root_of(&t, t.iter().find(|p| p.pid == pid).unwrap());
    assert_eq!(root(420), 400, "node under claude's subshell");
    assert_eq!(root(440), 400);
    assert_eq!(root(400), 400);
    assert_eq!(root(320), 320, "the login shell is its own root");
    assert_eq!(root(510), 500, "app helpers fold under the app");
    assert_eq!(root(300), 300);
}

#[test]
fn ssh_session_on_linux() {
    let mut t = vec![
        p(1, 0, "systemd", 10, 0),
        p(900, 1, "sshd", 5, 0),
        p(910, 900, "sshd-session", 5, 0),
        p(920, 910, "bash", 4, 0),
        p(930, 920, "claude", 500, 0),
        p(940, 930, "bash", 4, 0),
        p(950, 940, "node", 700, 0),
        p(960, 1, "containerd-shim", 10, 0),
        p(970, 960, "python3", 200, 0),
        p(980, 970, "python3", 150, 0),
    ];
    t.sort_by_key(|p| p.pid);
    let root = |pid: u32| root_of(&t, t.iter().find(|p| p.pid == pid).unwrap());
    assert_eq!(root(950), 930);
    assert_eq!(
        root(980),
        970,
        "a container's processes fold under its main process"
    );
}

#[test]
fn console_desktop_session_does_not_collapse_into_one_row() {
    let mut t = vec![
        p(1, 0, "systemd", 10, 0),
        p(600, 1, "login", 5, 0),
        p(610, 600, "bash", 4, 0),
        p(620, 610, "startx", 4, 0),
        p(630, 620, "xinit", 4, 0),
        p(640, 630, "sh", 4, 0),
        p(650, 640, "i3", 40, 0),
        p(660, 650, "alacritty", 80, 0),
        p(670, 660, "bash", 4, 0),
        p(680, 670, "claude", 500, 0),
        p(690, 680, "node", 700, 0),
        p(700, 650, "firefox", 900, 0),
    ];
    t.sort_by_key(|p| p.pid);
    let root = |pid: u32| root_of(&t, t.iter().find(|p| p.pid == pid).unwrap());
    assert_eq!(root(690), 680);
    assert_eq!(root(700), 650);
    assert_ne!(root(680), root(700));
}

#[test]
fn a_process_started_mid_sample_counts_all_its_cpu() {
    let mut t = vec![p(10, 1, "cargo", 100, 0)];
    t[0].cpu_ns = 150_000_000;
    let rows = rank(&mut t, &[], Duration::from_millis(200), false, true, 1);
    assert!((rows[0].cpu_pct - 75.0).abs() < 0.01, "{}", rows[0].cpu_pct);
}

#[test]
fn grouped_ranking_by_memory_and_cpu() {
    let mut t = mac_terminal();
    let before: Vec<(u32, u64)> = t.iter().map(|p| (p.pid, 0)).collect();
    let rows = rank(&mut t, &before, Duration::from_secs(1), true, false, 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].pid, rows[0].rss >> 20, rows[0].procs),
        (400, 1556, 5)
    );
    assert_eq!(rows[1].pid, 500);
    assert!((rows[0].cpu_pct - 45.0).abs() < 0.01, "{}", rows[0].cpu_pct);

    let rows = rank(&mut t, &before, Duration::from_secs(1), false, true, 3);
    let pids: Vec<u32> = rows.iter().map(|r| r.pid).collect();
    assert_eq!(pids, vec![420, 400, 440]);
}

#[cfg(target_os = "linux")]
#[test]
fn proc_stat_with_spaces_and_parens_in_comm() {
    let stat = b"4242 (my (odd) prog) S 1 4242 4242 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 1 0 1000 10000000 512 18446744073709551615";
    let p = spawnck::top::parse_stat(4242, stat, 4096, 10_000_000).unwrap();
    assert_eq!(p.ppid, 1);
    assert_eq!(p.rss, 512 * 4096);
    assert_eq!(p.cpu_ns, 300 * 10_000_000);
}

#[test]
fn only_the_short_n_flag_sets_the_row_count() {
    let top = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_spawnck"))
            .arg("top")
            .args(args)
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(top(&["--n", "3"]), Some(64));
    assert_eq!(top(&["--n=3"]), Some(64));
    assert_eq!(top(&["-n", "3", "--json"]), Some(0));
}

#[test]
fn process_names_cannot_reach_the_terminal_raw() {
    let mut name = String::new();
    let cases: [(&[u8], &str); 5] = [
        (b"plain", "plain"),
        (b"new\nline", "new?line"),
        (b"tab\tctl\x01\x1b[31m", "tab?ctl??[31m"),
        (
            "abcdefghijklmn\u{6f22}".as_bytes()[..15].as_ref(),
            "abcdefghijklmn\u{fffd}",
        ),
        (
            "\u{fc}n\u{ef}c\u{f8}d\u{e9}".as_bytes(),
            "\u{fc}n\u{ef}c\u{f8}d\u{e9}",
        ),
    ];
    for (raw, want) in cases {
        printable_name(raw, &mut name);
        assert_eq!(name, want, "{raw:?}");
    }
}
