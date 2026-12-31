//! Windows: one call gives every process with its cycles, context switches and private working
//! set, without opening any of them. That works for the window manager too, which belongs to
//! another user.

use crate::Look;
use std::sync::OnceLock;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentThread;
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

const PROCESSES: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);

// The start of each record, as Windows lays it out (the public header calls some of these
// fields "reserved"; they've been the same since Windows 7).
#[repr(C)]
struct Process {
    next: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    most_threads: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name_bytes: u16,
    name_room: u16,
    name: *const u16,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    session_key: usize,
    memory: [usize; 4],
    working_set: usize,
    more_memory: [usize; 6],
    private_pages: usize,
    io: [i64; 6],
}

#[repr(C)]
struct Thread {
    times: [i64; 3],
    waited: u32,
    start: usize,
    process: usize,
    thread: usize,
    priority: i32,
    base_priority: i32,
    switches: u32,
    state: u32,
    reason: u32,
}

/// Cycles in a millisecond, found by counting some on this thread.
fn cycles_per_ms() -> f64 {
    static RATE: OnceLock<f64> = OnceLock::new();
    *RATE.get_or_init(|| unsafe {
        let (mut rate, mut from, mut now, mut a, mut b) = (0i64, 0i64, 0i64, 0u64, 0u64);
        let _ = QueryPerformanceFrequency(&mut rate);
        let _ = QueryPerformanceCounter(&mut from);
        let _ = QueryThreadCycleTime(GetCurrentThread(), &mut a);
        loop {
            let _ = QueryPerformanceCounter(&mut now);
            if (now - from) * 1000 >= rate * 30 {
                break;
            }
        }
        let _ = QueryThreadCycleTime(GetCurrentThread(), &mut b);
        (b - a) as f64 / ((now - from) as f64 * 1000.0 / rate as f64)
    })
}

pub fn last_touch() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut i) };
    i.dwTime
}

pub fn look() -> Vec<Look> {
    let rate = cycles_per_ms();
    // 8-byte aligned, as the records need.
    let mut buffer: Vec<u64> = vec![0; 128 * 1024];
    loop {
        let mut needed = 0u32;
        let size = (buffer.len() * 8) as u32;
        let status = unsafe { NtQuerySystemInformation(PROCESSES, buffer.as_mut_ptr().cast(), size, &mut needed) };
        if status.is_ok() {
            break;
        }
        if needed <= size {
            return Vec::new();
        }
        buffer.resize(needed as usize / 8 + 8192, 0);
    }
    let mut out = Vec::new();
    let mut at = buffer.as_ptr().cast::<u8>();
    loop {
        let p = unsafe { &*at.cast::<Process>() };
        let threads = unsafe { std::slice::from_raw_parts(at.add(size_of::<Process>()).cast::<Thread>(), p.threads as usize) };
        let name = if p.name.is_null() { "Idle".into() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.name, p.name_bytes as usize / 2) }) };
        out.push(Look {
            pid: p.pid as u32,
            name,
            cpu_ms: p.cycles as f64 / rate,
            wakeups: threads.iter().map(|t| t.switches as u64).sum(),
            private_mb: p.private_working_set as f64 / 1048576.0,
            resident_mb: p.working_set as f64 / 1048576.0,
            threads: p.threads,
        });
        if p.next == 0 {
            return out;
        }
        at = unsafe { at.add(p.next as usize) };
    }
}
