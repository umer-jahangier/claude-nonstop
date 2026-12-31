//! The resource budget (native/spec/budget.md), measured on the real release build:
//!
//!     cargo test --release -p claude-nonstop-notch --test budget -- --nocapture
//!
//! All situations run at the same time, each in a process of its own. On shared build machines
//! the limits are doubled, because those are noisy; NOTCH_BUDGET_SECONDS sets how long.

mod common;
use common::*;
use std::time::Duration;

struct Limit {
    what: &'static str,
    cpu_ms: f64,
    wakeups: u64,
    private_mb: f64,
}

#[cfg(windows)]
const MEMORY: f64 = 10.0;
#[cfg(target_os = "macos")]
const MEMORY: f64 = 25.0;
#[cfg(all(unix, not(target_os = "macos")))]
const MEMORY: f64 = 10.0;

#[test]
fn stays_within_the_budget() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: only a release build says anything about the budget");
        return;
    }
    let slack = if std::env::var_os("CI").is_some() { 2.0 } else { 1.0 };
    let seconds = std::env::var("NOTCH_BUDGET_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let cases = [
        (snapshot("idle", ""), Limit { what: "nothing happening", cpu_ms: 5.0, wakeups: 5, private_mb: MEMORY }),
        (snapshot("working", ""), Limit { what: "icon moving", cpu_ms: 30.0, wakeups: u64::MAX, private_mb: MEMORY }),
        (snapshot("working", r#","hiddenUntil":4102444800000"#), Limit { what: "hidden", cpu_ms: 5.0, wakeups: 5, private_mb: MEMORY }),
        (snapshot("idle", r#","size":"thin""#), Limit { what: "thin line", cpu_ms: 5.0, wakeups: 5, private_mb: MEMORY }),
        (with_widget("idle", "", ""), Limit { what: "notch and widget", cpu_ms: 5.0, wakeups: 5, private_mb: MEMORY }),
        (with_widget("working", "", r#","look":"all","numbers":true"#), Limit { what: "both, moving", cpu_ms: 30.0, wakeups: u64::MAX, private_mb: MEMORY }),
    ];
    let running: Vec<_> = cases
        .iter()
        .map(|(s, _)| {
            let g = Gateway::start(s);
            let n = Notch::start(Some(&g));
            (g, n)
        })
        .collect();
    // Without a gateway it waits just as quietly.
    let alone = Notch::start(None);
    std::thread::sleep(Duration::from_secs(8));
    let mut pids: Vec<u32> = running.iter().map(|(_, n)| n.id()).collect();
    pids.push(alone.id());
    // Other programs, or somebody at the mouse, move windows about and wake it, as they should.
    // That can only add, so one quiet run says what it costs by itself.
    let mut broken = Vec::new();
    for again in 0..4 {
        broken = run(&pids, &cases.iter().map(|(_, l)| l).collect::<Vec<_>>(), seconds, slack);
        if broken.is_empty() {
            return;
        }
        eprintln!("over: {}{}", broken.join("; "), if again < 3 { ". Something may have happened on the screen; measuring again" } else { "" });
    }
    assert!(broken.is_empty(), "over the budget: {}", broken.join("; "));
}

fn run(pids: &[u32], limits: &[&Limit], seconds: f64, slack: f64) -> Vec<String> {
    let costs = measure::over(pids, Duration::from_secs_f64(seconds));
    assert_eq!(costs.len(), pids.len(), "all of them are still running");
    let nobody = Limit { what: "no gateway", cpu_ms: 5.0, wakeups: 5, private_mb: MEMORY };
    let mut broken = Vec::new();
    println!("\n{:<20}{:>12}{:>12}{:>14}   over {seconds} s", "", "CPU ms", "wake-ups", "private MB");
    for (c, l) in costs.iter().zip(limits.iter().copied().chain([&nobody])) {
        println!("{:<20}{:>12.2}{:>12}{:>14.2}   limit {} ms, {}, {} MB in 60 s", l.what, c.cpu_ms, c.wakeups, c.private_mb, l.cpu_ms, if l.wakeups == u64::MAX { "any".into() } else { l.wakeups.to_string() }, l.private_mb);
        let part = seconds / 60.0;
        if c.cpu_ms > l.cpu_ms * slack * part {
            broken.push(format!("{}: {:.2} ms of CPU", l.what, c.cpu_ms));
        }
        if l.wakeups != u64::MAX && c.wakeups as f64 > (l.wakeups as f64 * slack * part).max(2.0) {
            broken.push(format!("{}: woke up {} times", l.what, c.wakeups));
        }
        if c.private_mb > l.private_mb * slack {
            broken.push(format!("{}: {:.1} MB", l.what, c.private_mb));
        }
    }
    broken
}

/// The panel may use more, but only while it's open: 40 MB, and back within 15 seconds.
#[cfg(windows)]
#[test]
fn the_panel_gives_its_memory_back() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP};
    if cfg!(debug_assertions) {
        return;
    }
    let slack = if std::env::var_os("CI").is_some() { 2.0 } else { 1.0 };
    let g = Gateway::start(&snapshot("working", ""));
    let n = Notch::start(Some(&g));
    std::thread::sleep(Duration::from_secs(1));
    let t = touch_window(n.id());
    let tell = |m: u32, w: usize, at: isize| unsafe {
        SendMessageW(t, m, Some(WPARAM(w)), Some(LPARAM(at)));
    };
    let memory = || measure::look(n.id()).unwrap().private_mb;
    let before = memory();
    let mut most: f64 = 0.0;
    for _ in 0..10 {
        tell(WM_LBUTTONDOWN, 0, 14 << 16 | 36);
        tell(WM_LBUTTONUP, 0, 14 << 16 | 36);
        std::thread::sleep(Duration::from_millis(900));
        most = most.max(memory());
        tell(WM_KEYDOWN, 27, 0);
        std::thread::sleep(Duration::from_millis(700));
    }
    std::thread::sleep(Duration::from_secs(3));
    let after = memory();
    println!("\npanel: {before:.2} MB before, {most:.2} MB open, {after:.2} MB after closing it ten times   limits 40 and {MEMORY} MB");
    assert!(most <= 40.0 * slack && most > before, "{most:.1} MB while open");
    assert!(after <= MEMORY * slack, "{after:.1} MB after closing");
}

/// The glass panel above the widget takes parts of Windows the notch doesn't need. They have to
/// go as well.
#[cfg(windows)]
#[test]
fn the_glass_panel_gives_its_memory_back() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP};
    if cfg!(debug_assertions) || std::env::var_os("CI").is_some() {
        return;
    }
    let g = Gateway::start(&with_widget("working", r#","on":false"#, ""));
    let n = Notch::start(Some(&g));
    let w = window_of(n.id(), "claude-nonstop widget");
    wait("the widget", || unsafe { IsWindowVisible(w) }.as_bool());
    let click = || {
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            unsafe { SendMessageW(w, m, Some(WPARAM(0)), Some(LPARAM(20 << 16 | 30))) };
        }
    };
    std::thread::sleep(Duration::from_secs(1));
    let memory = || measure::look(n.id()).unwrap().private_mb;
    let before = memory();
    let mut most: f64 = 0.0;
    for _ in 0..10 {
        click();
        std::thread::sleep(Duration::from_millis(900));
        most = most.max(memory());
        click();
        std::thread::sleep(Duration::from_millis(700));
    }
    std::thread::sleep(Duration::from_secs(3));
    let after = memory();
    println!("\nglass panel: {before:.2} MB before, {most:.2} MB open, {after:.2} MB after closing it ten times   limits 40 and {MEMORY} MB");
    assert!(most <= 40.0 && most > before, "{most:.1} MB while open");
    assert!(after <= MEMORY, "{after:.1} MB after closing");
}
