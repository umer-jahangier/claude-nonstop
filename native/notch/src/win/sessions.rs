//! A session's window: found from its terminal's process, to bring it to the front, or to see
//! that the person is looking at it.

use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Console::{AttachConsole, FreeConsole, GetConsoleWindow, SetConsoleCtrlHandler};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Each process's parent. The desktop (explorer) counts as having none: it starts everything.
fn parents() -> HashMap<u32, u32> {
    let mut out = HashMap::new();
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut p).is_ok();
        while more {
            let n = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            if !String::from_utf16_lossy(&p.szExeFile[..n]).eq_ignore_ascii_case("explorer.exe") {
                out.insert(p.th32ProcessID, p.th32ParentProcessID);
            }
            more = Process32NextW(all, &mut p).is_ok();
        }
        let _ = CloseHandle(all);
    }
    out
}

/// A window somebody could look at: seen, with a title, and not owned by another.
fn window_of(process: u32) -> Option<HWND> {
    struct Look {
        process: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let tool = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if pid == look.process && IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && !tool && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid()) {
                look.found = Some(h);
                return false.into();
            }
        }
        true.into()
    }
    let mut look = Look { process, found: None };
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut look as *mut Look as isize)) };
    look.found
}

/// The console a process is attached to tells its window: the console's own, or, in Windows
/// Terminal, a hidden stand-in that belongs to the terminal's window.
fn console_window(process: u32) -> Option<HWND> {
    // A process has one console at a time, so this can't be done twice at once.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    unsafe {
        let _ = FreeConsole();
        // Ctrl+C typed there at that very moment isn't meant for us.
        let _ = SetConsoleCtrlHandler(None, true);
        AttachConsole(process).ok()?;
        let h = GetConsoleWindow();
        let _ = FreeConsole();
        if h.is_invalid() {
            return None;
        }
        let top = GetAncestor(h, GA_ROOTOWNER);
        let top = if top.is_invalid() { h } else { top };
        (IsWindowVisible(top).as_bool() && GetWindowTextLengthW(top) > 0).then_some(top)
    }
}

/// The window a session runs in, if there is one.
pub fn find(process: u32) -> Option<HWND> {
    if let Some(h) = console_window(process) {
        return Some(h);
    }
    let up = parents();
    let mut at = process;
    // Up through the shell to the program with the window (VS Code, say).
    for _ in 0..12 {
        let parent = *up.get(&at)?;
        if let Some(h) = window_of(at) {
            return Some(h);
        }
        if parent == 0 || parent == at {
            return None;
        }
        at = parent;
    }
    None
}

pub fn show(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        // The click on our panel gives us the right to do this.
        let _ = SetForegroundWindow(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// Opens a real terminal window for a moment.
    #[test]
    fn finds_the_window_a_session_runs_in() {
        const NEW_CONSOLE: u32 = 0x10;
        let mut c = std::process::Command::new("cmd.exe").args(["/c", "ping -n 6 127.0.0.1 > nul"]).creation_flags(NEW_CONSOLE).spawn().unwrap();
        // Until it has its window, the program this test was started from is all there is to find.
        let mut class = None;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(80));
            class = find(c.id()).map(super::super::under::class);
            if matches!(class.as_deref(), Some("ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS")) {
                break;
            }
        }
        let _ = c.kill();
        let _ = c.wait();
        // Build machines have no desktop to open one on.
        if std::env::var_os("CI").is_none() {
            assert!(matches!(class.as_deref(), Some("ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS")), "{class:?}");
        }
        assert_eq!(find(0xFFFF_FFF0), None);
    }
}
