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
