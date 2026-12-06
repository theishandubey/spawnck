use crate::units::Needs;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_LEASES: usize = 256;
pub const TTL_ONLY: u32 = 0;
const RECORD: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lease {
    pub id: u64,
    pub pid: u32,
    pub cpu_milli: u32,
    pub mem: u64,
    pub gpu: u64,
    pub expires_ms: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Reserved {
    pub mem: u64,
    pub gpu: u64,
    pub cpu: f32,
    pub count: usize,
}

impl Lease {
    fn worth(&self) -> (u64, u32, u64) {
        (
            self.mem.saturating_add(self.gpu),
            self.cpu_milli,
            self.expires_ms,
        )
    }

    pub fn new(pid: u32, needs: &Needs, ttl: Duration) -> Lease {
        static TAKEN: AtomicU64 = AtomicU64::new(0);
        let now = now_ms();
        let taken = TAKEN.fetch_add(1, Ordering::Relaxed);
        Lease {
            id: mix((now << 20)
                ^ taken
                ^ (pid as u64).rotate_left(20)
                ^ (std::process::id() as u64).rotate_left(40)),
            pid,
            cpu_milli: (needs.cpu * 1000.0).round() as u32,
            mem: needs.mem,
            gpu: needs.gpu,
            expires_ms: now.saturating_add(u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX)),
        }
    }

    pub fn ttl_left(&self) -> Duration {
        Duration::from_millis(self.expires_ms.saturating_sub(now_ms()))
    }

    fn encode(&self, out: &mut [u8]) {
        out[0..8].copy_from_slice(&self.id.to_le_bytes());
        out[8..12].copy_from_slice(&self.pid.to_le_bytes());
        out[12..16].copy_from_slice(&self.cpu_milli.to_le_bytes());
        out[16..24].copy_from_slice(&self.mem.to_le_bytes());
        out[24..32].copy_from_slice(&self.gpu.to_le_bytes());
        out[32..40].copy_from_slice(&self.expires_ms.to_le_bytes());
    }

    fn decode(b: &[u8; RECORD]) -> Lease {
        let u64_at = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap_or_default());
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap_or_default());
        Lease {
            id: u64_at(0),
            pid: u32_at(8),
            cpu_milli: u32_at(12),
            mem: u64_at(16),
            gpu: u64_at(24),
            expires_ms: u64_at(32),
        }
    }

    fn live(&self, now: u64) -> bool {
        self.expires_ms > now && (self.pid == TTL_ONLY || pid_alive(self.pid))
    }
}

pub struct Book {
    file: File,
    leases: [Lease; MAX_LEASES],
    len: usize,
}

impl Book {
    pub fn open(exclusive: bool) -> Result<Book, String> {
        let path = lease_path();
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| format!("creating {}: {e}", dir.display()))?;
        }
        if let Some(dir) = path.parent() {
            check_private(dir)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
            .map_err(|e| format!("opening {}: {e}", path.display()))?;
        let op = if exclusive {
            libc::LOCK_EX
        } else {
            libc::LOCK_SH
        };
        loop {
            if unsafe { libc::flock(file.as_raw_fd(), op) } == 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(format!("locking {}: {err}", path.display()));
            }
        }
        let mut book = Book {
            file,
            leases: [Lease::decode(&[0; RECORD]); MAX_LEASES],
            len: 0,
        };
        book.load()?;
        Ok(book)
    }

    fn load(&mut self) -> Result<(), String> {
        let mut buf = [0u8; RECORD * MAX_LEASES];
        let mut len = 0;
        while len < buf.len() {
            match self.file.read(&mut buf[len..]) {
                Ok(0) => break,
                Ok(n) => len += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("reading leases: {e}")),
            }
        }
        let now = now_ms();
        for rec in buf[..len].as_chunks::<RECORD>().0 {
            let lease = Lease::decode(rec);
            if lease.live(now) {
                self.leases[self.len] = lease;
                self.len += 1;
            }
        }
        Ok(())
    }

    pub fn leases(&self) -> &[Lease] {
        &self.leases[..self.len]
    }

    pub fn reserved(&self) -> Reserved {
        self.leases()
            .iter()
            .fold(Reserved::default(), |r, l| Reserved {
                mem: r.mem + l.mem,
                gpu: r.gpu + l.gpu,
                cpu: r.cpu + l.cpu_milli as f32 / 1000.0,
                count: r.count + 1,
            })
    }

    pub fn add(&mut self, lease: Lease) -> Result<bool, String> {
        if self.len == MAX_LEASES {
            let least = (0..self.len)
                .min_by_key(|&i| self.leases[i].worth())
                .unwrap_or(0);
            if lease.worth() <= self.leases[least].worth() {
                return Ok(false);
            }
            self.leases[least] = lease;
        } else {
            self.leases[self.len] = lease;
            self.len += 1;
        }
        self.save().map(|_| true)
    }

    pub fn release(&mut self, id: u64) -> Result<bool, String> {
        let Some(i) = self.leases().iter().position(|l| l.id == id) else {
            return Ok(false);
        };
        self.leases.copy_within(i + 1..self.len, i);
        self.len -= 1;
        self.save().map(|_| true)
    }

    fn save(&mut self) -> Result<(), String> {
        let mut buf = [0u8; RECORD * MAX_LEASES];
        for (lease, out) in self.leases().iter().zip(buf.as_chunks_mut::<RECORD>().0) {
            lease.encode(out);
        }
        let bytes = &buf[..self.len * RECORD];
        let file = &mut self.file;
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.write_all(bytes))
            .and_then(|_| file.set_len(bytes.len() as u64))
            .map_err(|e| format!("writing leases: {e}"))
    }
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

pub fn lease_id(id: u64) -> String {
    format!("{id:016x}")
}

pub fn parse_lease_id(s: &str) -> Result<u64, String> {
    let hex = s.trim();
    if hex.is_empty() || hex.len() > 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("bad lease id {s:?}"));
    }
    u64::from_str_radix(hex, 16).map_err(|_| format!("bad lease id {s:?}"))
}

pub fn lease_path() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    let env_dir = |key: &str| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(target_os = "linux") {
        env_dir("XDG_RUNTIME_DIR")
            .map(|d| d.join("spawnck"))
            .unwrap_or_else(|| std::env::temp_dir().join(format!("spawnck-{uid}")))
    } else {
        env_dir("TMPDIR")
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("spawnck-{uid}"))
    };
    dir.join("leases")
}

fn check_private(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta =
        std::fs::symlink_metadata(dir).map_err(|e| format!("checking {}: {e}", dir.display()))?;
    let uid = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(format!(
            "{} must be a directory owned by uid {uid} with mode 0700",
            dir.display()
        ));
    }
    Ok(())
}

pub fn pid_alive(pid: u32) -> bool {
    let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
