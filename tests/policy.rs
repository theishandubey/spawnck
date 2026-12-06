use spawnck::config::{resolve_from, Amount, Profile};
use spawnck::lease::Reserved;
use spawnck::out::exit_code;
use spawnck::policy::{decide, Verdict};
use spawnck::signals::Snapshot;
use spawnck::units::{parse_duration, parse_needs, parse_size, Needs, Size};
use std::time::Duration;

const G: u64 = 1 << 30;

fn machine(total_g: u64, avail_g: f64) -> Snapshot {
    Snapshot {
        mem_total: Some(total_g * G),
        mem_avail: Some((avail_g * G as f64) as u64),
        load1: Some(1.0),
        cores: Some(8.0),
        ..Snapshot::default()
    }
}

fn needs(spec: &str) -> Needs {
    parse_needs(spec).unwrap()
}

struct Case {
    name: &'static str,
    snap: Snapshot,
    held: Reserved,
    needs: Option<&'static str>,
    verdict: Verdict,
    fits: Option<u32>,
    exit: i32,
}

#[test]
fn verdict_table() {
    let p = Profile::default();
    let held_4g = Reserved {
        mem: 4 * G,
        count: 2,
        ..Reserved::default()
    };
    let cases = [
        Case {
            name: "idle machine",
            snap: machine(16, 12.0),
            held: Reserved::default(),
            needs: None,
            verdict: Verdict::Go,
            fits: None,
            exit: 0,
        },
        Case {
            name: "mem under warn",
            snap: machine(16, 2.0),
            held: Reserved::default(),
            needs: None,
            verdict: Verdict::Wait,
            fits: None,
            exit: 75,
        },
        Case {
            name: "mem under crit",
            snap: machine(16, 0.5),
            held: Reserved::default(),
            needs: None,
            verdict: Verdict::Deny,
            fits: None,
            exit: 69,
        },
        Case {
            name: "needs fit three times",
            snap: machine(16, 7.0),
            held: Reserved::default(),
            needs: Some("mem=2G"),
            verdict: Verdict::Go,
            fits: Some(3),
            exit: 0,
        },
        Case {
            name: "needs do not fit yet",
            snap: machine(16, 4.0),
            held: Reserved::default(),
            needs: Some("mem=4G"),
            verdict: Verdict::Wait,
            fits: Some(0),
            exit: 75,
        },
        Case {
            name: "needs never fit",
            snap: machine(16, 12.0),
            held: Reserved::default(),
            needs: Some("mem=20G"),
            verdict: Verdict::Deny,
            fits: Some(0),
            exit: 69,
        },
        Case {
            name: "leases eat headroom",
            snap: machine(16, 7.0),
            held: held_4g,
            needs: Some("mem=2G"),
            verdict: Verdict::Go,
            fits: Some(1),
            exit: 0,
        },
        Case {
            name: "cpu is the limit",
            snap: machine(16, 12.0),
            held: Reserved::default(),
            needs: Some("mem=1G,cpu=3"),
            verdict: Verdict::Go,
            fits: Some(2),
            exit: 0,
        },
        Case {
            name: "more cpu than cores",
            snap: machine(16, 12.0),
            held: Reserved::default(),
            needs: Some("cpu=9"),
            verdict: Verdict::Deny,
            fits: Some(0),
            exit: 69,
        },
        Case {
            name: "empty snapshot fails open",
            snap: Snapshot::default(),
            held: Reserved::default(),
            needs: Some("mem=2G"),
            verdict: Verdict::Go,
            fits: None,
            exit: 0,
        },
    ];
    for c in cases {
        let n = c.needs.map(needs);
        let d = decide(&c.snap, &p, &c.held, n.as_ref());
        assert_eq!(d.verdict, c.verdict, "{}: {d:?}", c.name);
        assert_eq!(d.fits, c.fits, "{}: {d:?}", c.name);
        assert_eq!(exit_code(d.verdict), c.exit, "{}", c.name);
    }
}

#[test]
fn pressure_signals_rate_against_the_profile() {
    let p = Profile::default();
    let base = machine(16, 12.0);
    let cases = [
        (
            Snapshot {
                psi_mem_some: Some(12.0),
                ..base
            },
            Verdict::Wait,
        ),
        (
            Snapshot {
                psi_mem_some: Some(30.0),
                ..base
            },
            Verdict::Deny,
        ),
        (
            Snapshot {
                psi_cpu_some: Some(50.0),
                ..base
            },
            Verdict::Wait,
        ),
        (
            Snapshot {
                load1: Some(25.0),
                ..base
            },
            Verdict::Deny,
        ),
        (
            Snapshot {
                macos_pressure: Some(1),
                ..base
            },
            Verdict::Go,
        ),
        (
            Snapshot {
                macos_pressure: Some(2),
                ..base
            },
            Verdict::Wait,
        ),
        (
            Snapshot {
                macos_pressure: Some(4),
                ..base
            },
            Verdict::Deny,
        ),
        (
            Snapshot {
                swap_total: Some(8 * G),
                swap_used: Some(5 * G),
                ..base
            },
            Verdict::Wait,
        ),
        (
            Snapshot {
                swap_total: Some(0),
                swap_used: Some(0),
                ..base
            },
            Verdict::Go,
        ),
        (
            Snapshot {
                swap_total: Some(3 * G),
                swap_used: Some(2 * G + G / 10),
                macos_pressure: Some(1),
                ..base
            },
            Verdict::Go,
        ),
    ];
    for (snap, want) in cases {
        let d = decide(&snap, &p, &Reserved::default(), None);
        assert_eq!(d.verdict, want, "{snap:?} -> {d:?}");
    }
}

#[test]
fn host_load_is_rated_against_online_cpus_not_the_quota() {
    let snap = Snapshot {
        load1: Some(40.0),
        cores: Some(2.0),
        cpus_online: Some(64.0),
        ..machine(16, 12.0)
    };
    let d = decide(
        &snap,
        &Profile::default(),
        &Reserved::default(),
        Some(&needs("cpu=1")),
    );
    assert_eq!((d.verdict, d.fits), (Verdict::Go, Some(2)), "{d:?}");
    let busy = Snapshot {
        load1: Some(63.5),
        ..snap
    };
    let d = decide(
        &busy,
        &Profile::default(),
        &Reserved::default(),
        Some(&needs("cpu=1")),
    );
    assert_eq!((d.verdict, d.fits), (Verdict::Wait, Some(0)), "{d:?}");
}

#[test]
fn gpu_needs_count_against_memory_on_macos() {
    let n = needs("mem=1G,gpu=3G").on_this_machine();
    if cfg!(target_os = "macos") {
        assert_eq!((n.mem, n.gpu), (4 * G, 0));
    } else {
        assert_eq!((n.mem, n.gpu), (G, 3 * G));
    }
}

#[test]
fn deny_reason_names_the_signal() {
    let snap = Snapshot {
        psi_mem_some: Some(40.0),
        ..machine(16, 12.0)
    };
    let d = decide(&snap, &Profile::default(), &Reserved::default(), None);
    assert_eq!(d.why, "mem pressure 40.0%");
}

#[test]
fn gpu_needs_use_gpu_headroom() {
    let snap = Snapshot {
        gpu_total: Some(8 * G),
        gpu_used: Some(2 * G),
        ..machine(16, 12.0)
    };
    let d = decide(
        &snap,
        &Profile::default(),
        &Reserved::default(),
        Some(&needs("gpu=3G")),
    );
    assert_eq!((d.verdict, d.fits), (Verdict::Go, Some(2)));
    let d = decide(
        &snap,
        &Profile::default(),
        &Reserved::default(),
        Some(&needs("gpu=7G")),
    );
    assert_eq!((d.verdict, d.fits), (Verdict::Wait, Some(0)));
    let d = decide(
        &snap,
        &Profile::default(),
        &Reserved::default(),
        Some(&needs("gpu=9G")),
    );
    assert_eq!(d.verdict, Verdict::Deny);
}

#[test]
fn builtin_profiles() {
    let agents = resolve_from(None, "agents").unwrap();
    assert_eq!(agents.mem_avail_warn, Amount::Percent(25.0));
    assert_eq!(agents.mem_avail_crit, Amount::Percent(5.0));
    let builds = resolve_from(None, "builds").unwrap();
    assert_eq!(builds.load_per_core_warn, 2.0);
    assert!(resolve_from(None, "nope").is_err());
}

#[test]
fn user_config_overlays_and_inherits() {
    let text = r#"
[profile.default]
mem_reserve = "2G"

[profile.agents]
psi_mem_warn = 5

[profile.gpu]
inherit = "agents"
gpu = true
"#;
    let gpu = resolve_from(Some(text), "gpu").unwrap();
    assert_eq!(gpu.mem_reserve, 2 * G);
    assert_eq!(gpu.mem_avail_warn, Amount::Percent(25.0));
    assert_eq!(gpu.psi_mem_warn, 5.0);
    assert!(gpu.gpu);
    assert_eq!(gpu.name, "gpu");
}

#[test]
fn bad_config_is_an_error() {
    assert!(resolve_from(
        Some("[profile.default]\nmem_avail_wran = \"5%\""),
        "default"
    )
    .is_err());
    assert!(resolve_from(
        Some("[profile.default]\nmem_avail_warn = \"500%\""),
        "default"
    )
    .is_err());
    assert!(resolve_from(
        Some("[profile.a]\ninherit = \"b\"\n[profile.b]\ninherit = \"a\""),
        "a"
    )
    .is_err());
    assert!(resolve_from(Some("[profile.default]\npsi_cpu_warn = 90"), "default").is_err());
    assert!(resolve_from(
        Some("[profile.default]\nmem_avail_crit = \"30%\""),
        "default"
    )
    .is_err());
    assert!(resolve_from(
        Some("[profile.default]\nswap_used_warn = \"90%\""),
        "default"
    )
    .is_err());
    assert!(resolve_from(
        Some("[profile.default]\nmacos_pressure_warn = 8"),
        "default"
    )
    .is_err());
}

#[test]
fn units() {
    assert_eq!(parse_size("2G").unwrap(), 2 * G);
    assert_eq!(parse_size("1.5g").unwrap(), 3 * G / 2);
    assert_eq!(parse_size("512MiB").unwrap(), 512 << 20);
    assert!(parse_size("2X").is_err());
    assert_eq!(
        needs("mem=2G,gpu=1G,cpu=2"),
        Needs {
            mem: 2 * G,
            gpu: G,
            cpu: 2.0
        }
    );
    assert!(parse_needs("ram=2G").is_err());
    assert!(parse_needs("mem").is_err());
    assert!(parse_needs("mem=1G,mem=2G").is_err());
    assert!(parse_needs("mem=1G, cpu=2 ,gpu=1G").is_ok());
    assert_eq!(parse_duration("30s").unwrap(), Duration::from_secs(30));
    assert_eq!(parse_duration("5m").unwrap(), Duration::from_secs(300));
    assert_eq!(parse_duration("250ms").unwrap(), Duration::from_millis(250));
    assert!(parse_duration("5d").is_err());
    assert!(parse_duration("99999999999999999999h").is_err());
    assert_eq!(Size(G + G / 10).to_string(), "1.1G");
    assert_eq!(Size(2 * G).to_string(), "2G");
    assert_eq!(Size(1023).to_string(), "1023B");
}

#[test]
fn lease_max_defaults_to_ten_minutes_and_must_be_a_duration() {
    use std::time::Duration;
    assert_eq!(
        resolve_from(None, "default").unwrap().lease_max,
        Duration::from_secs(600)
    );
    let agents = resolve_from(Some("[profile.default]\nlease_max = \"2m\""), "agents").unwrap();
    assert_eq!(agents.lease_max, Duration::from_secs(120));
    for bad in ["\"0s\"", "\"soon\"", "30"] {
        let text = format!("[profile.default]\nlease_max = {bad}");
        assert!(resolve_from(Some(&text), "default").is_err(), "{bad}");
    }
}
