use super::{cpus_online, usable_cores, Signals, Snapshot};
use mach2::kern_return::{kern_return_t, KERN_SUCCESS};
use mach2::mach_init::mach_host_self;
use mach2::mach_types::host_t;
use mach2::message::mach_msg_type_number_t;
use mach2::vm_statistics::vm_statistics64;
use mach2::vm_types::integer_t;
use std::ffi::CStr;
use std::mem::{size_of, MaybeUninit};

const HOST_VM_INFO64: i32 = 4;

extern "C" {
    fn host_statistics64(
        host: host_t,
        flavor: i32,
        info: *mut integer_t,
        count: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
}

pub struct Macos {
    page_size: u64,
    mem_total: Option<u64>,
}

impl Macos {
    pub fn system() -> Macos {
        Macos {
            page_size: sysctl::<u64>(c"hw.pagesize").unwrap_or(4096),
            mem_total: sysctl::<u64>(c"hw.memsize"),
        }
    }
}

impl Signals for Macos {
    fn read(&mut self) -> Snapshot {
        let mut s = Snapshot {
            mem_total: self.mem_total,
            cores: usable_cores(),
            cpus_online: cpus_online(),
            ..Snapshot::default()
        };
        if let (Some(total), Some(vm)) = (self.mem_total, vm_stats()) {
            let page = self.page_size;
            let internal = vm.internal_page_count as u64;
            let purgeable = vm.purgeable_count as u64;
            let used = (internal.saturating_sub(purgeable)
                + vm.wire_count as u64
                + vm.compressor_page_count as u64)
                * page;
            s.mem_avail = Some(total.saturating_sub(used));
        }
        if let Some(sw) = sysctl::<libc::xsw_usage>(c"vm.swapusage") {
            s.swap_total = Some(sw.xsu_total);
            s.swap_used = Some(sw.xsu_used);
        }
        s.macos_pressure = sysctl::<i32>(c"kern.memorystatus_vm_pressure_level").map(|v| v as u32);
        let mut load = [0f64; 1];
        if unsafe { libc::getloadavg(load.as_mut_ptr(), 1) } == 1 {
            s.load1 = Some(load[0] as f32);
        }
        s
    }
}

fn vm_stats() -> Option<vm_statistics64> {
    let mut vm = MaybeUninit::<vm_statistics64>::zeroed();
    let mut count =
        (size_of::<vm_statistics64>() / size_of::<integer_t>()) as mach_msg_type_number_t;
    let rc = unsafe {
        host_statistics64(
            mach_host_self(),
            HOST_VM_INFO64,
            vm.as_mut_ptr() as *mut integer_t,
            &mut count,
        )
    };
    (rc == KERN_SUCCESS).then(|| unsafe { vm.assume_init() })
}

fn sysctl<T: Copy>(name: &CStr) -> Option<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut len = size_of::<T>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr() as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == size_of::<T>()).then(|| unsafe { value.assume_init() })
}

pub struct ProcInfo {
    pub ppid: u32,
    pub comm: [u8; 16],
    pub comm_len: usize,
    pub rss: u64,
    pub cpu_ns: u64,
}

pub struct Timebase {
    numer: u64,
    denom: u64,
}

impl Default for Timebase {
    fn default() -> Timebase {
        let mut info = mach2::mach_time::mach_timebase_info { numer: 1, denom: 1 };
        unsafe { mach2::mach_time::mach_timebase_info(&mut info) };
        Timebase {
            numer: info.numer.max(1) as u64,
            denom: info.denom.max(1) as u64,
        }
    }
}

impl Timebase {
    fn to_ns(&self, ticks: u64) -> u64 {
        (ticks as u128 * self.numer as u128 / self.denom as u128) as u64
    }
}

pub fn list_pids(out: &mut Vec<i32>) {
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let want = (n.max(0) as usize + 64).min(crate::top::MAX_PROCS);
    out.clear();
    out.resize(want, 0);
    let bytes = (want * size_of::<i32>()) as i32;
    let got = unsafe { libc::proc_listallpids(out.as_mut_ptr() as *mut libc::c_void, bytes) };
    out.truncate(got.max(0) as usize);
    out.retain(|&p| p > 0);
}

pub fn proc_info(pid: i32, tb: &Timebase) -> Option<ProcInfo> {
    let mut bsd = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let rc = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            bsd.as_mut_ptr() as *mut libc::c_void,
            size,
        )
    };
    if rc != size {
        return None;
    }
    let bsd = unsafe { bsd.assume_init() };
    let mut task = MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = size_of::<libc::proc_taskinfo>() as i32;
    let rc = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            task.as_mut_ptr() as *mut libc::c_void,
            size,
        )
    };
    let (rss, cpu_ns) = if rc == size {
        let t = unsafe { task.assume_init() };
        (
            t.pti_resident_size,
            tb.to_ns(t.pti_total_user + t.pti_total_system),
        )
    } else {
        (0, 0)
    };
    let mut comm = [0u8; 16];
    for (dst, &src) in comm.iter_mut().zip(bsd.pbi_comm.iter()) {
        *dst = src as u8;
    }
    let comm_len = comm.iter().position(|&b| b == 0).unwrap_or(comm.len());
    Some(ProcInfo {
        ppid: bsd.pbi_ppid,
        comm,
        comm_len,
        rss,
        cpu_ns,
    })
}

pub fn proc_name(pid: i32, buf: &mut [u8]) -> usize {
    let n =
        unsafe { libc::proc_name(pid, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as u32) };
    n.max(0) as usize
}

pub fn peak_footprint(pid: i32) -> Option<(u64, u64)> {
    let mut info = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr() as *mut libc::rusage_info_t,
        )
    };
    (rc == 0).then(|| {
        let i = unsafe { info.assume_init() };
        (i.ri_lifetime_max_phys_footprint, i.ri_resident_size)
    })
}
