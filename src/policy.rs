use crate::config::Profile;
use crate::lease::Reserved;
use crate::signals::Snapshot;
use crate::units::{Needs, Size};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Go,
    Wait,
    Deny,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Go => "go",
            Verdict::Wait => "wait",
            Verdict::Deny => "deny",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    Ok,
    Warn,
    Crit,
}

impl Rating {
    pub fn as_str(self) -> &'static str {
        match self {
            Rating::Ok => "ok",
            Rating::Warn => "warn",
            Rating::Crit => "critical",
        }
    }

    fn verdict(self) -> Verdict {
        match self {
            Rating::Ok => Verdict::Go,
            Rating::Warn => Verdict::Wait,
            Rating::Crit => Verdict::Deny,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SignalRating {
    pub name: &'static str,
    pub rating: Rating,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub verdict: Verdict,
    pub why: String,
    pub never_fits: bool,
    pub headroom_mem: Option<u64>,
    pub headroom_cpu: Option<f32>,
    pub headroom_gpu: Option<u64>,
    pub fits: Option<u32>,
    pub signals: Vec<SignalRating>,
}

pub fn rate(s: &Snapshot, p: &Profile, held: &Reserved) -> Vec<SignalRating> {
    let mut out = Vec::with_capacity(8);
    let mut push = |name, rating, detail: String| {
        out.push(SignalRating {
            name,
            rating,
            detail,
        })
    };

    if let (Some(total), Some(avail)) = (s.mem_total, s.mem_avail) {
        let free = avail.saturating_sub(held.mem);
        let warn = p.mem_avail_warn.of(total);
        let crit = p.mem_avail_crit.of(total);
        let (rating, detail) = if free < crit {
            (
                Rating::Crit,
                format!("mem available {} < critical {}", Size(free), Size(crit)),
            )
        } else if free < warn {
            (
                Rating::Warn,
                format!("mem available {} < warn {}", Size(free), Size(warn)),
            )
        } else {
            (Rating::Ok, format!("mem available {}", Size(free)))
        };
        push("mem_avail", rating, detail);
    }

    if let (Some(total), Some(used)) = (s.swap_total, s.swap_used) {
        let swap_grows_on_demand = s.macos_pressure.is_some();
        if swap_grows_on_demand {
            push(
                "swap_used",
                Rating::Ok,
                format!(
                    "swap used {} of {} (not rated: macOS adds swap as needed)",
                    Size(used),
                    Size(total)
                ),
            );
        } else if total > 0 {
            let warn = p.swap_used_warn.of(total);
            let crit = p.swap_used_crit.of(total);
            let rating = level(used as f64, warn as f64, crit as f64);
            push(
                "swap_used",
                rating,
                format!("swap used {} of {}", Size(used), Size(total)),
            );
        }
    }

    if let (Some(load), Some(cores)) = (s.load1, s.cpus_online.or(s.cores)) {
        if cores > 0.0 {
            let per_core = load / cores;
            let rating = level(
                per_core as f64,
                p.load_per_core_warn as f64,
                p.load_per_core_crit as f64,
            );
            push("load", rating, format!("load per core {per_core:.2}"));
        }
    }

    if let Some(psi) = s.psi_mem_some {
        let rating = level(psi as f64, p.psi_mem_warn as f64, p.psi_mem_crit as f64);
        push("psi_mem", rating, format!("mem pressure {psi:.1}%"));
    }

    if let Some(psi) = s.psi_cpu_some {
        let rating = level(psi as f64, p.psi_cpu_warn as f64, p.psi_cpu_crit as f64);
        push("psi_cpu", rating, format!("cpu pressure {psi:.1}%"));
    }

    if let Some(lvl) = s.macos_pressure {
        let rating = if lvl >= p.macos_pressure_crit {
            Rating::Crit
        } else if lvl >= p.macos_pressure_warn {
            Rating::Warn
        } else {
            Rating::Ok
        };
        push(
            "macos_pressure",
            rating,
            format!("memory pressure level {lvl}"),
        );
    }

    out
}

fn level(value: f64, warn: f64, crit: f64) -> Rating {
    if value >= crit {
        Rating::Crit
    } else if value >= warn {
        Rating::Warn
    } else {
        Rating::Ok
    }
}

pub fn decide(s: &Snapshot, p: &Profile, held: &Reserved, needs: Option<&Needs>) -> Decision {
    let signals = rate(s, p, held);
    let worst = signals.iter().max_by_key(|r| r.rating);
    let mut verdict = worst.map_or(Verdict::Go, |r| r.rating.verdict());
    let mut why = match worst {
        Some(r) if r.rating != Rating::Ok => r.detail.clone(),
        _ => String::from("ok"),
    };

    let headroom_mem = s
        .mem_avail
        .map(|a| a.saturating_sub(held.mem).saturating_sub(p.mem_reserve));
    let headroom_cpu = match (s.cores, s.load1) {
        (Some(c), Some(l)) => {
            let idle = s.cpus_online.unwrap_or(c) - l;
            Some((c.min(idle) - held.cpu).max(0.0))
        }
        _ => None,
    };
    let headroom_gpu = match (s.gpu_total, s.gpu_used) {
        (Some(t), Some(u)) => Some(t.saturating_sub(u).saturating_sub(held.gpu)),
        _ => None,
    };

    let mut never_fits = false;
    let mut fits = None;
    if let Some(n) = needs.filter(|n| !n.is_empty()) {
        let checks = [
            (
                "mem",
                n.mem as f64,
                s.mem_total.map(|t| t.saturating_sub(p.mem_reserve) as f64),
                headroom_mem.map(|h| h as f64),
            ),
            (
                "gpu",
                n.gpu as f64,
                s.gpu_total.map(|t| t as f64),
                headroom_gpu.map(|h| h as f64),
            ),
            (
                "cpu",
                n.cpu as f64,
                s.cores.map(|c| c as f64),
                headroom_cpu.map(|h| h as f64),
            ),
        ];
        let mut need_verdict = Verdict::Go;
        let mut need_why = None;
        let mut count = u32::MAX;
        for (name, need, max, room) in checks {
            if need <= 0.0 {
                continue;
            }
            let (Some(max), Some(room)) = (max, room) else {
                continue;
            };
            if need > max {
                never_fits = true;
                need_verdict = Verdict::Deny;
                need_why = Some(format!(
                    "needs {name} {} > machine max {}",
                    show(name, need),
                    show(name, max)
                ));
                count = 0;
                break;
            }
            let n_fit = (room / need).floor().min(u32::MAX as f64) as u32;
            count = count.min(n_fit);
            if n_fit == 0 && need_verdict == Verdict::Go {
                need_verdict = Verdict::Wait;
                need_why = Some(format!(
                    "{name} available {}, need {}",
                    show(name, room),
                    show(name, need)
                ));
            }
        }
        if count != u32::MAX {
            fits = Some(count);
        }
        if need_verdict > verdict || (never_fits && need_verdict == verdict) {
            verdict = need_verdict;
            why = need_why.unwrap_or(why);
        }
    }

    Decision {
        verdict,
        why,
        never_fits,
        headroom_mem,
        headroom_cpu,
        headroom_gpu,
        fits,
        signals,
    }
}

fn show(resource: &str, v: f64) -> String {
    if resource == "cpu" {
        format!("{v:.1} cores")
    } else {
        Size(v as u64).to_string()
    }
}
