use super::{cpus_online, usable_cores, Signals, Snapshot};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const BUF: usize = 4096;

pub struct Linux {
    root: PathBuf,
    buf: [u8; BUF],
}

impl Linux {
    pub fn system() -> Linux {
        Linux::at("/")
    }

    pub fn at(root: impl AsRef<Path>) -> Linux {
        Linux {
            root: root.as_ref().to_path_buf(),
            buf: [0; BUF],
        }
    }

    fn load(&mut self, rel: &str) -> Option<&[u8]> {
        read_into(&self.root.join(rel), &mut self.buf)
    }

    fn cgroup_dir(&mut self) -> Option<PathBuf> {
        let rel = cgroup_v2_path(self.load("proc/self/cgroup")?)?;
        let rel = std::str::from_utf8(rel)
            .ok()?
            .trim_start_matches('/')
            .to_owned();
        Some(self.root.join("sys/fs/cgroup").join(rel))
    }

    fn cgroup_file(&mut self, dir: &Path, name: &str) -> Option<&[u8]> {
        read_into(&dir.join(name), &mut self.buf)
    }
}

impl Signals for Linux {
    fn read(&mut self) -> Snapshot {
        let mut s = Snapshot::default();
        if let Some(m) = self.load("proc/meminfo") {
            s.mem_total = field_value(m, b"MemTotal:").map(|k| k * 1024);
            s.mem_avail = field_value(m, b"MemAvailable:").map(|k| k * 1024);
            let swap_total = field_value(m, b"SwapTotal:");
            let swap_free = field_value(m, b"SwapFree:");
            s.swap_total = swap_total.map(|k| k * 1024);
            if let (Some(t), Some(f)) = (swap_total, swap_free) {
                s.swap_used = Some(t.saturating_sub(f) * 1024);
            }
        }
        if let Some(p) = self.load("proc/pressure/memory") {
            s.psi_mem_some = psi_avg10(p, b"some");
            s.psi_mem_full = psi_avg10(p, b"full");
        }
        s.psi_cpu_some = self
            .load("proc/pressure/cpu")
            .and_then(|p| psi_avg10(p, b"some"));
        s.psi_io_some = self
            .load("proc/pressure/io")
            .and_then(|p| psi_avg10(p, b"some"));
        s.load1 = self.load("proc/loadavg").and_then(first_f32);
        s.cores = usable_cores();
        s.cpus_online = cpus_online();

        if let Some(dir) = self.cgroup_dir() {
            apply_cgroup(self, &dir, &mut s);
        }
        s
    }
}

fn apply_cgroup(l: &mut Linux, leaf: &Path, s: &mut Snapshot) {
    let top = l.root.join("sys/fs/cgroup");
    let mut limited_dir = None;
    for dir in leaf.ancestors().take_while(|d| d.starts_with(&top)) {
        let Some(max) = l.cgroup_file(dir, "memory.max").and_then(limit_value) else {
            continue;
        };
        let reclaimable = l
            .cgroup_file(dir, "memory.stat")
            .and_then(|st| field_value(st, b"inactive_file "))
            .unwrap_or(0);
        let current = l
            .cgroup_file(dir, "memory.current")
            .and_then(parse_u64)
            .map(|c| c.saturating_sub(reclaimable));
        s.mem_limit = Some(s.mem_limit.map_or(max, |m| m.min(max)));
        s.mem_total = Some(s.mem_total.map_or(max, |t| t.min(max)));
        if let Some(cur) = current {
            let room = max.saturating_sub(cur);
            s.mem_avail = Some(s.mem_avail.map_or(room, |a| a.min(room)));
        }
        limited_dir.get_or_insert(dir);
    }
    let Some(dir) = limited_dir else { return };
    if let Some(p) = l.cgroup_file(dir, "memory.pressure") {
        if let Some(some) = psi_avg10(p, b"some") {
            s.psi_mem_some = Some(some);
            s.psi_mem_full = psi_avg10(p, b"full");
        }
    }
}

pub fn read_into<'a>(path: &Path, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut f = File::open(path).ok()?;
    let mut len = 0;
    while len < buf.len() {
        match f.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(&buf[..len])
}

pub fn field_value(buf: &[u8], key: &[u8]) -> Option<u64> {
    buf.split(|&b| b == b'\n')
        .find(|line| line.starts_with(key))
        .and_then(|line| parse_u64(&line[key.len()..]))
}

pub fn psi_avg10(buf: &[u8], kind: &[u8]) -> Option<f32> {
    let line = buf.split(|&b| b == b'\n').find(|l| l.starts_with(kind))?;
    let field = line
        .split(|&b| b == b' ')
        .find_map(|f| f.strip_prefix(b"avg10="))?;
    parse_f32(field)
}

pub fn first_f32(buf: &[u8]) -> Option<f32> {
    parse_f32(buf.split(|&b| b == b' ').next()?)
}

pub fn cgroup_v2_path(buf: &[u8]) -> Option<&[u8]> {
    buf.split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"0::"))
        .map(trim)
}

pub fn limit_value(buf: &[u8]) -> Option<u64> {
    let v = trim(buf);
    if v == b"max" {
        None
    } else {
        parse_u64(v)
    }
}

pub fn parse_u64(buf: &[u8]) -> Option<u64> {
    let digits = trim(buf);
    let end = digits
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    digits[..end].iter().try_fold(0u64, |acc, &d| {
        acc.checked_mul(10)?.checked_add((d - b'0') as u64)
    })
}

pub fn parse_f32(buf: &[u8]) -> Option<f32> {
    std::str::from_utf8(trim(buf)).ok()?.parse().ok()
}

pub fn trim(buf: &[u8]) -> &[u8] {
    let start = buf
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(buf.len());
    let end = buf
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |p| p + 1);
    &buf[start..end]
}
