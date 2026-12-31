//! Small questions to Windows: the time, the screen, the person's wishes about movement, a font
//! for letters Archivo doesn't have, and waiting for the gateway's file.

use notch_core::model::{Clock, Local};
use notch_core::place::Area;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{FILETIME, POINT, SYSTEMTIME, WAIT_OBJECT_0};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    fn local(&self, ms: i64) -> Local {
        // Windows counts 100 ns from 1601.
        let ticks = (ms as i128 * 10_000 + 116_444_736_000_000_000).max(0) as u64;
        let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        unsafe {
            let _ = FileTimeToSystemTime(&ft, &mut utc);
            let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut local);
        }
        Local { year: local.wYear as i32, month: local.wMonth as u32, day: local.wDay as u32, weekday: local.wDayOfWeek as u32, hour: local.wHour as u32, minute: local.wMinute as u32 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Screen {
    /// The whole screen, and the part the taskbar leaves free.
    pub all: Area,
    pub free: Area,
    pub scale: f32,
}

/// The main screen, where the notch lives.
pub fn screen() -> Screen {
    unsafe {
        let m = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let area = |r: windows::Win32::Foundation::RECT| Area::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        Screen { all: area(i.rcMonitor), free: area(i.rcWork), scale: x as f32 / 96.0 }
    }
}

/// Whether the person switched animations off (Settings, Accessibility, Visual effects).
pub fn wants_still() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    !on.as_bool()
}

fn personal(name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (key, name) = (wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), wide(name));
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut n)) }.is_ok().then_some(v)
}
/// Whether the taskbar is light.
pub fn light_taskbar() -> bool {
    personal("SystemUsesLightTheme") == Some(1)
}
/// Whether Windows lets things show through each other ("Transparency effects").
pub fn shows_through() -> bool {
    personal("EnableTransparency") != Some(0)
}

/// A font of Windows that likely has this letter.
pub fn find_font(c: char) -> Option<(Vec<u8>, u32)> {
    let dir = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("Fonts");
    let v = c as u32;
    let files: &[&str] = match v {
        0x0600..=0x07FF | 0x0590..=0x05FF | 0xFB1D..=0xFEFC => &["segoeui.ttf", "tahoma.ttf"],
        0x0900..=0x0DFF => &["Nirmala.ttc", "Nirmala.ttf"],
        0x0E00..=0x0EFF => &["LeelawUI.ttf"],
        0x1100..=0x11FF | 0xAC00..=0xD7AF => &["malgun.ttf"],
        0x3040..=0x30FF => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
        0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => &["msyh.ttc", "simsun.ttc", "YuGothM.ttc"],
        0x1F000..=0x1FFFF | 0x2600..=0x27BF => &["seguiemj.ttf", "seguisym.ttf"],
        _ => &["segoeui.ttf", "seguisym.ttf"],
    };
    files.iter().find_map(|f| std::fs::read(dir.join(f)).ok()).map(|d| (d, 0))
}

/// Opens an address of ours in the browser.
pub fn open(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // Only ever our own page on this computer.
    if !url.starts_with("http://127.0.0.1:") {
        return;
    }
    let (verb, url) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(url.as_ptr()), None, None, SW_SHOWNORMAL) };
}

/// What the panel used goes back to Windows, not just to our own heap.
pub fn give_back_memory() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

/// Blocks until a file in this folder is written again, or appears.
pub fn wait_for(file: &Path, seen: Option<SystemTime>) {
    let now = || std::fs::metadata(file).and_then(|m| m.modified()).ok();
    // Without its folder there's nothing to watch: the closest one that exists tells when it comes.
    let mut dir = file.parent().unwrap_or(Path::new("."));
    while !dir.is_dir() {
        match dir.parent() {
            Some(p) => dir = p,
            None => break,
        }
    }
    unsafe {
        let name = wide(dir);
        // Listening starts here, so a change right after the look below isn't missed.
        let Ok(h) = FindFirstChangeNotificationW(PCWSTR(name.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) else {
            // Can't be watched. Waiting a while is all that's left.
            std::thread::sleep(Duration::from_secs(60));
            return;
        };
        while now() == seen {
            if WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 || FindNextChangeNotification(h).is_err() {
                break;
            }
        }
        let _ = FindCloseChangeNotification(h);
    }
}
