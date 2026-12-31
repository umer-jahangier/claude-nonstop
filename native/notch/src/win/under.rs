//! What lies under the notch: heard from Windows when a window comes to the front, is moved,
//! sized, minimised or restored. Between those there's nothing to look at.

use notch_core::place::Area;
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// Called when something under the notch may have changed: true when a window only moved.
    static CHANGED: Cell<Option<fn(bool)>> = const { Cell::new(None) };
    static FRONT: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

pub struct Watch {
    always: Vec<HWINEVENTHOOK>,
    front: HWINEVENTHOOK,
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Only windows themselves. Their carets, scroll bars and pointers move all the time.
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE && hwnd != FRONT.get() {
        return;
    }
    if let Some(f) = CHANGED.get() {
        f(event == EVENT_OBJECT_LOCATIONCHANGE);
    }
}

fn hook(from: u32, to: u32, process: u32, thread: u32) -> HWINEVENTHOOK {
    unsafe { SetWinEventHook(from, to, None, Some(heard), process, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
}

impl Watch {
    pub fn start(changed: fn(bool)) -> Watch {
        CHANGED.set(Some(changed));
        Watch { always: vec![hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0), hook(EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND, 0, 0), hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, 0, 0)], front: HWINEVENTHOOK::default() }
    }
    /// Nothing is shown, so nothing needs to be known.
    pub fn rest(&mut self) {
        if !self.front.is_invalid() {
            let _ = unsafe { UnhookWinEvent(self.front) };
            self.front = HWINEVENTHOOK::default();
        }
        FRONT.set(HWND::default());
    }
    /// Follows the window in front, and only that one, as it moves: every window on the system
    /// moving would wake us all the time.
    pub fn follow_front(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if front == FRONT.get() {
            return;
        }
        FRONT.set(front);
        if !self.front.is_invalid() {
            let _ = unsafe { UnhookWinEvent(self.front) };
        }
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(front, Some(&mut process)) };
        self.front = if thread == 0 { HWINEVENTHOOK::default() } else { hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, process, thread) };
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for h in self.always.iter().chain([&self.front]) {
            let _ = unsafe { UnhookWinEvent(*h) };
        }
        CHANGED.set(None);
    }
}

pub fn class(hwnd: HWND) -> String {
    let mut name = [0u16; 80];
    let n = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

/// The window's real edges, without the invisible border Windows adds for grabbing it.
pub fn bounds(hwnd: HWND) -> Option<Area> {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut RECT).cast(), size_of::<RECT>() as u32).is_err() {
            GetWindowRect(hwnd, &mut r).ok()?;
        }
    }
    Some(area(r))
}

fn area(r: RECT) -> Area {
    Area::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

/// Whether the window in front touches this place, or fills the screen: all that can change
/// while it's being moved, and quickly answered.
pub fn front_touches(place: Area, screen: Area) -> (bool, bool) {
    let front = unsafe { GetForegroundWindow() };
    let Some(b) = bounds(front).filter(|_| !front.is_invalid()) else { return (false, false) };
    (b.touches(&place), b.covers(&screen))
}

// The desktop, the taskbar and the like aren't apps.
const SHELL: [&str; 10] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow", "TopLevelWindowForOverflowXamlIsland", "MultitaskingViewFrame", "ForegroundStaging", "TaskListThumbnailWnd"];

/// Whether this is an app's window that can be seen.
fn app(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        // Overlays that let clicks through, such as ours.
        if ex & WS_EX_TRANSPARENT.0 != 0 {
            return false;
        }
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        if process == GetCurrentProcessId() {
            return false;
        }
        // On another virtual desktop, or a store app that isn't open.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        cloaked == 0 && !SHELL.contains(&class(hwnd).as_str())
    }
}

/// Whether any app's window touches this place.
pub fn covered(place: Area) -> bool {
    struct Look {
        place: Area,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, look: LPARAM) -> windows::core::BOOL {
        let look = unsafe { &mut *(look.0 as *mut Look) };
        // The cheap question first: nearly all windows are somewhere else or can't be seen.
        let mut r = RECT::default();
        let near = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() } && area(r).touches(&look.place);
        if near && app(hwnd) && bounds(hwnd).is_some_and(|b| b.w > 1.0 && b.h > 1.0 && b.touches(&look.place)) {
            look.found = true;
        }
        (!look.found).into()
    }
    let mut look = Look { place, found: false };
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut look as *mut Look as isize)) };
    look.found
}

/// Whether the window in front fills this screen: a video, a game, a presentation.
pub fn full_screen(screen: Area) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() || !app(front) {
            return false;
        }
        // Maximised over a taskbar that hides itself isn't full screen.
        let style = GetWindowLongW(front, GWL_STYLE) as u32;
        if IsZoomed(front).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        bounds(front).is_some_and(|b| b.covers(&screen))
    }
}

/// Whether a program runs as administrator. None: we may not even look, so it has more rights
/// than we have.
fn elevated(process: windows::Win32::Foundation::HANDLE) -> Option<bool> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let mut token = Default::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = GetTokenInformation(token, TokenElevation, Some((&mut e as *mut TOKEN_ELEVATION).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        let _ = CloseHandle(token);
        Some(ok.is_ok() && e.TokenIsElevated != 0)
    }
}

/// Whether the window in front belongs to a program with more rights than ours, one running as
/// administrator. Windows doesn't let us pass clicks on to those. Running as administrator
/// ourselves, we may.
pub fn front_is_out_of_reach() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return pid != 0 };
        let more = elevated(process).unwrap_or(true);
        let _ = CloseHandle(process);
        more && elevated(GetCurrentProcess()) != Some(true)
    }
}
