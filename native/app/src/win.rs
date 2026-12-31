//! The window on Windows: the frame Windows gives every program (its shadow, its round corners,
//! edges to pull, snapping), without the title bar, and the blurred desktop behind the page.

use glass::{Glass, Tone};
use std::os::windows::ffi::OsStrExt;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use super::Do;
use windows::core::{Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForMultipleObjects, EVENT_MODIFY_STATE, INFINITE};
use windows::Win32::UI::Shell::{DefSubclassProc, IShellLinkW, SetWindowSubclass, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "claude-nonstop app";

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Opens an address in the person's browser.
pub fn open(url: &str) {
    let (verb, url) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(url.as_ptr()), None, None, SW_SHOWNORMAL) };
}

// ------------------------------------------------------------------ one window only

/// Two events only this person's programs can set: one to come forward, one to close. Whoever
/// makes them first has the window.
pub struct Knock([HANDLE; 2]);
unsafe impl Send for Knock {}

impl Knock {
    pub fn claim(plain: &str) -> Option<Knock> {
        unsafe {
            let name = wide(plain);
            let h = CreateEventW(None, false, false, PCWSTR(name.as_ptr())).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // The other one may come to the front, because this one was just started by hand.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
                return None;
            }
            let out = wide(format!("{plain}-quit"));
            Some(Knock([h, CreateEventW(None, false, false, PCWSTR(out.as_ptr())).ok()?]))
        }
    }
    /// What somebody at the door wants. It sleeps until then.
    pub fn wait(&self) -> Option<Do> {
        match unsafe { WaitForMultipleObjects(&self.0, false, INFINITE) }.0 {
            0 => Some(Do::Front),
            1 => Some(Do::Leave),
            _ => None,
        }
    }
    /// Asks the window that's open to close, if there is one.
    pub fn leave(name: &str) {
        let name = wide(format!("{name}-quit"));
        unsafe {
            if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) {
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

// ------------------------------------------------------------------ the Start menu

/// Puts the app into the Start menu, or takes it out again.
pub fn start_menu(on: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let menu = std::path::PathBuf::from(std::env::var_os("APPDATA").ok_or("no APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs");
    let link = menu.join("claude-nonstop.lnk");
    if !on {
        return match std::fs::remove_file(&link) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&menu)?;
    let exe = std::env::current_exe()?;
    let (exe, dir) = (wide(&exe), wide(exe.parent().ok_or("no folder")?));
    let about = wide("Accounts, keys and limits for Claude Code, Codex and Cursor");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let s: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        s.SetPath(PCWSTR(exe.as_ptr()))?;
        s.SetWorkingDirectory(PCWSTR(dir.as_ptr()))?;
        s.SetDescription(PCWSTR(about.as_ptr()))?;
        s.SetIconLocation(PCWSTR(exe.as_ptr()), 0)?;
        let link = wide(&link);
        s.cast::<IPersistFile>()?.Save(PCWSTR(link.as_ptr()), true)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ the frame

pub struct Frame {
    glass: Option<Glass>,
}

impl Frame {
    pub fn new(window: &Window) -> Frame {
        let hwnd = HWND(window.hwnd() as *mut _);
        unsafe {
            // The program's own icon, large for the taskbar and small for the list of windows.
            for (kind, size) in [(ICON_BIG, GetSystemMetrics(SM_CXICON)), (ICON_SMALL, GetSystemMetrics(SM_CXSMICON))] {
                if let Ok(icon) = LoadImageW(GetModuleHandleW(None).ok().map(Into::into), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, size, size, LR_SHARED) {
                    SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
                }
            }
            let _ = SetWindowSubclass(hwnd, Some(procedure), 1, 0);
            let set = |what, value: u32| {
                let _ = DwmSetWindowAttribute(hwnd, what, (&value as *const u32).cast(), 4);
            };
            set(DWMWA_USE_IMMERSIVE_DARK_MODE, BOOL(1).0 as u32);
            set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
            // The design's edge, white at 20% over the dark glass. Windows draws it.
            set(DWMWA_BORDER_COLOR, COLORREF(0x0039_3C3E).0);
        }
        let s = window.inner_size();
        // Where nothing can be blurred, the page's dark ground stands on black.
        let glass = Glass::new(hwnd, (0.0, 0.0), (s.width as f32, s.height as f32), 0.0, Tone { color: 1.5, white: 0.62 }).and_then(|g| g.play(0.0, |_| (0.0, 1.0, 1.0)).map(|()| g));
        if let Err(e) = &glass {
            super::log(&format!("no glass, a dark window instead: {e}"));
        }
        Frame { glass: glass.ok() }
    }
    pub fn sized(&mut self, w: u32, h: u32) {
        if let Some(g) = &self.glass {
            let _ = g.size(w as f32, h as f32);
        }
    }
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        match m {
            // Never shown as "not in front", so the glass stays glass.
            WM_NCACTIVATE => DefSubclassProc(h, m, WPARAM(1), LPARAM(-1)),
            _ => DefSubclassProc(h, m, w, l),
        }
    }
}
