pub mod gpu;
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    pub mem_total: Option<u64>,
    pub mem_avail: Option<u64>,
    pub mem_limit: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_used: Option<u64>,
    pub psi_mem_some: Option<f32>,
    pub psi_mem_full: Option<f32>,
    pub psi_cpu_some: Option<f32>,
    pub psi_io_some: Option<f32>,
    pub load1: Option<f32>,
    pub cores: Option<f32>,
    pub cpus_online: Option<f32>,
    pub macos_pressure: Option<u32>,
    pub gpu_total: Option<u64>,
    pub gpu_used: Option<u64>,
}

pub trait Signals {
    fn read(&mut self) -> Snapshot;
}

pub enum Source {
    Live { os: Box<OsBackend>, gpu: gpu::Probe },
    File(PathBuf),
}

#[cfg(target_os = "linux")]
pub type OsBackend = linux::Linux;
#[cfg(target_os = "macos")]
pub type OsBackend = macos::Macos;

pub const SNAPSHOT_ENV: &str = "SPAWNCK_SNAPSHOT";

impl Source {
    pub fn from_env() -> Source {
        match std::env::var_os(SNAPSHOT_ENV) {
            Some(path) => Source::File(path.into()),
            None => Source::Live {
                os: Box::new(OsBackend::system()),
                gpu: gpu::Probe::default(),
            },
        }
    }

    pub fn read(&mut self, want_gpu: bool) -> Result<Snapshot, String> {
        match self {
            Source::Live { os, gpu } => {
                let mut snap = os.read();
                if want_gpu {
                    if let Some((used, total)) = gpu.read() {
                        snap.gpu_used = Some(used);
                        snap.gpu_total = Some(total);
                    }
                }
                Ok(snap)
            }
            Source::File(path) => {
                let text = std::fs::read(&*path)
                    .map_err(|e| format!("reading {}: {e}", path.display()))?;
                serde_json::from_slice(&text)
                    .map_err(|e| format!("parsing {}: {e}", path.display()))
            }
        }
    }
}

pub fn cpus_online() -> Option<f32> {
    let n = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    (n > 0).then_some(n as f32)
}

pub fn usable_cores() -> Option<f32> {
    std::thread::available_parallelism()
        .ok()
        .map(|n| n.get() as f32)
}
