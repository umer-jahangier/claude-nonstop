//! Linux: /proc, as in native/reference/linux-notch-test/measure.py.

use crate::Look;
use std::fs;

fn field(text: &str, name: &str) -> u64 {
    text.lines().find(|l| l.starts_with(name)).and_then(|l| l[name.len()..].split_whitespace().next()).and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub fn look() -> Vec<Look> {
    let Ok(all) = fs::read_dir("/proc") else { return Vec::new() };
    all.flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let dir = e.path();
            let name = fs::read_to_string(dir.join("comm")).ok()?.trim().to_string();
            let rollup = fs::read_to_string(dir.join("smaps_rollup")).unwrap_or_default();
            let (mut cpu, mut wakeups, mut threads) = (0u64, 0u64, 0u32);
            for t in fs::read_dir(dir.join("task")).ok()?.flatten() {
                // Time on the processor, in nanoseconds: finer than the ticks in `stat`.
                cpu += fs::read_to_string(t.path().join("schedstat")).ok().and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
                let status = fs::read_to_string(t.path().join("status")).unwrap_or_default();
                wakeups += field(&status, "voluntary_ctxt_switches:") + field(&status, "nonvoluntary_ctxt_switches:");
                threads += 1;
            }
            Some(Look {
                pid,
                name,
                cpu_ms: cpu as f64 / 1e6,
                wakeups,
                private_mb: (field(&rollup, "Private_Clean:") + field(&rollup, "Private_Dirty:")) as f64 / 1024.0,
                resident_mb: field(&rollup, "Rss:") as f64 / 1024.0,
                threads,
            })
        })
        .collect()
}

pub fn last_touch() -> u32 {
    0
}
