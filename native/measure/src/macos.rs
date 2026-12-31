//! macOS: proc_pid_rusage, which counts wake-ups itself. "Private" is the physical footprint,
//! the number Activity Monitor calls Memory.

use crate::Look;
use std::ffi::CStr;

/// How many nanoseconds one tick of the system's clock is.
#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}
extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

pub fn look() -> Vec<Look> {
    unsafe {
        let mut pids = vec![0i32; 8192];
        let bytes = libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32);
        pids.truncate(bytes.max(0) as usize);
        // Times come in units of the machine's clock.
        let mut unit = Timebase { numer: 0, denom: 0 };
        mach_timebase_info(&mut unit);
        let to_ms = unit.numer as f64 / unit.denom.max(1) as f64 / 1e6;
        pids.into_iter()
            .filter(|p| *p > 0)
            .filter_map(|pid| {
                let mut name = [0i8; 256];
                libc::proc_name(pid, name.as_mut_ptr().cast(), 256);
                let mut u: libc::rusage_info_v4 = std::mem::zeroed();
                if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&mut u as *mut libc::rusage_info_v4).cast()) != 0 {
                    return None;
                }
                Some(Look {
                    pid: pid as u32,
                    name: CStr::from_ptr(name.as_ptr().cast()).to_string_lossy().into_owned(),
                    cpu_ms: (u.ri_user_time + u.ri_system_time) as f64 * to_ms,
                    wakeups: u.ri_interrupt_wkups + u.ri_pkg_idle_wkups,
                    private_mb: u.ri_phys_footprint as f64 / 1048576.0,
                    resident_mb: u.ri_resident_size as f64 / 1048576.0,
                    threads: 0,
                })
            })
            .collect()
    }
}

pub fn last_touch() -> u32 {
    0
}
