use crate::config::Profile;
use crate::lease::{lease_id, now_ms, Lease, Reserved};
use crate::policy::{Decision, Verdict};
use crate::signals::Snapshot;
use crate::units::Size;
use std::io::Write;

pub const EXIT_GO: i32 = 0;
pub const EXIT_USAGE: i32 = 64;
pub const EXIT_DENY: i32 = 69;
pub const EXIT_SOFTWARE: i32 = 70;
pub const EXIT_WAIT: i32 = 75;
pub const EXIT_HOOK_BLOCK: i32 = 2;

pub const OUT_BUF: usize = 8192;

pub fn exit_code(v: Verdict) -> i32 {
    match v {
        Verdict::Go => EXIT_GO,
        Verdict::Wait => EXIT_WAIT,
        Verdict::Deny => EXIT_DENY,
    }
}

pub fn json_str(out: &mut Vec<u8>, s: &str) {
    let _ = serde_json::to_writer(&mut *out, s);
}

fn opt_f32(out: &mut Vec<u8>, v: Option<f32>) {
    match v {
        Some(v) if v.is_finite() => {
            let _ = write!(out, "{}", (v * 10.0).round() / 10.0);
        }
        _ => out.extend_from_slice(b"null"),
    }
}

fn opt_size(out: &mut Vec<u8>, v: Option<u64>) {
    match v {
        Some(v) => {
            let _ = write!(out, "\"{}\"", Size(v));
        }
        None => out.extend_from_slice(b"null"),
    }
}

pub fn decision_json(out: &mut Vec<u8>, d: &Decision, s: &Snapshot, timed_out: bool) {
    out.extend_from_slice(b"{\"v\":\"");
    out.extend_from_slice(d.verdict.as_str().as_bytes());
    out.extend_from_slice(b"\",\"why\":");
    json_str(out, &d.why);
    out.extend_from_slice(b",\"headroom\":{\"mem\":");
    opt_size(out, d.headroom_mem);
    out.extend_from_slice(b",\"cpu\":");
    opt_f32(out, d.headroom_cpu);
    out.extend_from_slice(b",\"gpu\":");
    opt_size(out, d.headroom_gpu);
    out.extend_from_slice(b"},\"fits\":");
    match d.fits {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.extend_from_slice(b"null"),
    }
    out.extend_from_slice(b",\"pressure\":{\"cpu\":");
    opt_f32(out, s.psi_cpu_some);
    out.extend_from_slice(b",\"mem\":");
    opt_f32(out, s.psi_mem_some);
    out.extend_from_slice(b",\"io\":");
    opt_f32(out, s.psi_io_some);
    out.push(b'}');
    if timed_out {
        out.extend_from_slice(b",\"timed_out\":true");
    }
    out.push(b'}');
}

pub fn lease_json(out: &mut Vec<u8>, l: &Lease) {
    out.pop();
    let _ = write!(
        out,
        ",\"lease\":{{\"id\":\"{}\",\"ttl_s\":{}}}}}",
        lease_id(l.id),
        l.ttl_left().as_secs_f32().round()
    );
}

pub fn lease_human(out: &mut Vec<u8>, l: &Lease) {
    let _ = write!(
        out,
        " · lease {} for {:.0}s",
        lease_id(l.id),
        l.ttl_left().as_secs_f32()
    );
}

pub fn status_json(out: &mut Vec<u8>, d: &Decision, s: &Snapshot, p: &Profile, held: &Reserved) {
    decision_json(out, d, s, false);
    out.pop();
    out.extend_from_slice(b",\"profile\":");
    json_str(out, &p.name);
    let _ = write!(out, ",\"lease_max_s\":{}", p.lease_max.as_secs());
    out.extend_from_slice(b",\"signals\":[");
    for (i, r) in d.signals.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"name\":");
        json_str(out, r.name);
        out.extend_from_slice(b",\"rating\":");
        json_str(out, r.rating.as_str());
        out.extend_from_slice(b",\"detail\":");
        json_str(out, &r.detail);
        out.push(b'}');
    }
    let _ = write!(
        out,
        "],\"leases\":{{\"active\":{},\"mem\":\"{}\",\"gpu\":\"{}\",\"cpu\":{}}}}}",
        held.count,
        Size(held.mem),
        Size(held.gpu),
        (held.cpu * 10.0).round() / 10.0
    );
}

pub fn decision_human(out: &mut Vec<u8>, d: &Decision, s: &Snapshot) {
    let _ = write!(out, "{} · {}", d.verdict.as_str(), d.why);
    if !d.why.starts_with("mem") {
        if let Some(m) = d.headroom_mem {
            let _ = write!(out, " · mem available {}", Size(m));
        }
    }
    if let Some(n) = d.fits {
        let _ = write!(out, " · fits {n}");
    }
    if !d.why.starts_with("cpu pressure") {
        if let Some(p) = s.psi_cpu_some {
            let _ = write!(out, " · cpu pressure {p:.0}%");
        }
    }
}

pub fn status(
    out: &mut Vec<u8>,
    d: &Decision,
    s: &Snapshot,
    p: &Profile,
    held: &Reserved,
    leases: &[Lease],
) {
    let _ = writeln!(out, "verdict   {} · {}", d.verdict.as_str(), d.why);
    let _ = writeln!(out, "profile   {}", p.name);
    let _ = writeln!(out, "\nsignals");
    for r in &d.signals {
        let _ = writeln!(
            out,
            "  {:<15} {:<9} {}",
            r.name,
            r.rating.as_str(),
            r.detail
        );
    }
    let missing = [
        ("mem_total", s.mem_total.is_none()),
        ("mem_avail", s.mem_avail.is_none()),
        ("swap", s.swap_total.is_none()),
        ("load", s.load1.is_none()),
        ("cores", s.cores.is_none()),
        (
            "psi_mem",
            cfg!(target_os = "linux") && s.psi_mem_some.is_none(),
        ),
        (
            "psi_cpu",
            cfg!(target_os = "linux") && s.psi_cpu_some.is_none(),
        ),
        (
            "psi_io",
            cfg!(target_os = "linux") && s.psi_io_some.is_none(),
        ),
        (
            "macos_pressure",
            cfg!(target_os = "macos") && s.macos_pressure.is_none(),
        ),
        ("gpu", p.gpu && s.gpu_total.is_none()),
    ];
    for (name, gone) in missing {
        if gone {
            let _ = writeln!(out, "  {name:<15} n/a       unavailable, skipped");
        }
    }
    let _ = writeln!(out, "\nmachine");
    let size = |v: Option<u64>| v.map_or("n/a".to_string(), |v| Size(v).to_string());
    let _ = writeln!(out, "  mem total       {}", size(s.mem_total));
    if let Some(limit) = s.mem_limit {
        let _ = writeln!(out, "  cgroup limit    {}", Size(limit));
    }
    let _ = writeln!(out, "  mem available   {}", size(s.mem_avail));
    let _ = writeln!(
        out,
        "  swap used       {} of {}",
        size(s.swap_used),
        size(s.swap_total)
    );
    let _ = writeln!(
        out,
        "  load / cores    {} / {}",
        s.load1.map_or("n/a".into(), |l| format!("{l:.2}")),
        s.cores.map_or("n/a".into(), |c| format!("{c}"))
    );
    if let (Some(used), Some(total)) = (s.gpu_used, s.gpu_total) {
        let _ = writeln!(out, "  gpu mem used    {} of {}", Size(used), Size(total));
    }
    let _ = writeln!(out, "\nthresholds (warn / critical)");
    let _ = writeln!(out, "  mem_reserve     {}", Size(p.mem_reserve));
    if let Some(total) = s.mem_total {
        let _ = writeln!(
            out,
            "  mem_avail       {} / {}",
            Size(p.mem_avail_warn.of(total)),
            Size(p.mem_avail_crit.of(total))
        );
    }
    if let Some(total) = s.swap_total.filter(|&t| t > 0) {
        let _ = writeln!(
            out,
            "  swap_used       {} / {}",
            Size(p.swap_used_warn.of(total)),
            Size(p.swap_used_crit.of(total))
        );
    }
    let _ = writeln!(
        out,
        "  load_per_core   {} / {}",
        p.load_per_core_warn, p.load_per_core_crit
    );
    if cfg!(target_os = "linux") {
        let _ = writeln!(
            out,
            "  psi_mem         {}% / {}%",
            p.psi_mem_warn, p.psi_mem_crit
        );
        let _ = writeln!(
            out,
            "  psi_cpu         {}% / {}%",
            p.psi_cpu_warn, p.psi_cpu_crit
        );
    } else {
        let _ = writeln!(
            out,
            "  macos_pressure  {} / {}",
            p.macos_pressure_warn, p.macos_pressure_crit
        );
    }
    let _ = writeln!(out, "  lease_max       {}s", p.lease_max.as_secs());
    let _ = writeln!(
        out,
        "\nleases    {} active, holding mem {} gpu {} cpu {:.1}",
        held.count,
        Size(held.mem),
        Size(held.gpu),
        held.cpu
    );
    let now = now_ms();
    for l in leases {
        let _ = writeln!(
            out,
            "  {} pid {:<7} mem {:<6} gpu {:<6} cpu {:<4} {}s left",
            lease_id(l.id),
            l.pid,
            Size(l.mem).to_string(),
            Size(l.gpu).to_string(),
            l.cpu_milli as f32 / 1000.0,
            l.expires_ms.saturating_sub(now) / 1000
        );
    }
}

pub fn flush(out: &[u8]) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(out);
    let _ = stdout.flush();
}
