use super::linux::parse_u64;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CACHE_FOR: Duration = Duration::from_secs(2);
const MIB: u64 = 1024 * 1024;

#[derive(Default)]
pub struct Probe {
    cached: Option<(Instant, Option<(u64, u64)>)>,
}

impl Probe {
    pub fn read(&mut self) -> Option<(u64, u64)> {
        if let Some((at, value)) = self.cached {
            if at.elapsed() < CACHE_FOR {
                return value;
            }
        }
        let value = query();
        self.cached = Some((Instant::now(), value));
        value
    }
}

fn query() -> Option<(u64, u64)> {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_csv(&out.stdout)
}

pub fn parse_csv(out: &[u8]) -> Option<(u64, u64)> {
    let mut roomiest: Option<(u64, u64)> = None;
    for line in out.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let mut cols = line.split(|&b| b == b',');
        let (Some(used), Some(total)) = (
            cols.next().and_then(parse_u64),
            cols.next().and_then(parse_u64),
        ) else {
            continue;
        };
        let (used, total) = (used * MIB, total * MIB);
        let free = total.saturating_sub(used);
        if roomiest.is_none_or(|(u, t)| free > t.saturating_sub(u)) {
            roomiest = Some((used, total));
        }
    }
    roomiest
}
