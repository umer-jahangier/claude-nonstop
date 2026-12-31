//! What a running program costs: CPU time, how often it woke up, and its memory. It only looks:
//! it starts nothing, and needs no special rights.

use std::thread::sleep;
use std::time::{Duration, Instant};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
mod system;

/// One look at a process.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub pid: u32,
    pub name: String,
    /// CPU time used so far.
    pub cpu_ms: f64,
    /// How often its threads were switched to: each time it woke up counts at least once.
    pub wakeups: u64,
    /// Memory only this process has, in MB.
    pub private_mb: f64,
    pub resident_mb: f64,
    pub threads: u32,
}

/// What a process did over some time.
#[derive(Clone, Debug)]
pub struct Cost {
    pub pid: u32,
    pub name: String,
    pub seconds: f64,
    pub cpu_ms: f64,
    pub wakeups: u64,
    pub private_mb: f64,
    pub resident_mb: f64,
    pub threads: u32,
}

impl Cost {
    pub fn json(&self) -> String {
        format!(
            "{{\"name\":\"{}\",\"pid\":{},\"seconds\":{:.1},\"cpu_ms\":{:.2},\"wakeups\":{},\"private_mb\":{:.2},\"resident_mb\":{:.2},\"threads\":{}}}",
            self.name.replace(['"', '\\'], ""),
            self.pid,
            self.seconds,
            self.cpu_ms,
            self.wakeups,
            self.private_mb,
            self.resident_mb,
            self.threads
        )
    }
}

/// Every process with this name (without its extension) or this number.
pub fn find(what: &str) -> Vec<Look> {
    let name = what.trim_end_matches(".exe").to_lowercase();
    let pid = what.parse::<u32>().ok();
    system::look()
        .into_iter()
        .filter(|p| Some(p.pid) == pid || p.name.trim_end_matches(".exe").to_lowercase() == name)
        .collect()
}

pub fn look(pid: u32) -> Option<Look> {
    system::look().into_iter().find(|p| p.pid == pid)
}

/// Changes whenever a person touches the mouse or keyboard, where the system says so. Something
/// is always happening then, so a measurement of "nothing happening" has to be made again.
pub fn last_touch() -> u32 {
    system::last_touch()
}

/// Watches these processes for a while. One that ends meanwhile is left out.
pub fn over(pids: &[u32], time: Duration) -> Vec<Cost> {
    let from = Instant::now();
    let before = system::look();
    sleep(time);
    let after = system::look();
    let seconds = from.elapsed().as_secs_f64();
    pids.iter()
        .filter_map(|pid| {
            let a = before.iter().find(|p| p.pid == *pid)?;
            let b = after.iter().find(|p| p.pid == *pid)?;
            Some(Cost {
                pid: *pid,
                name: b.name.clone(),
                seconds,
                cpu_ms: (b.cpu_ms - a.cpu_ms).max(0.0),
                wakeups: b.wakeups.saturating_sub(a.wakeups),
                private_mb: b.private_mb,
                resident_mb: b.resident_mb,
                threads: b.threads,
            })
        })
        .collect()
}
