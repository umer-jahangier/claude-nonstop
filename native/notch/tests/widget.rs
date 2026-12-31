//! The taskbar widget against a taskbar of our own: centred or left-aligned, full of apps,
//! hiding itself, and started anew. Explorer's is never touched.
#![cfg(windows)]

mod common;
use common::*;
use std::sync::mpsc;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// It has a thread of its own that answers, like Explorer's.
struct Bar {
    hwnd: usize,
    buttons: Vec<usize>,
    w: i32,
    h: i32,
    y: i32,
}
const TRAY: i32 = 258;
const APP: i32 = 44;
/// So few apps that there's room beside them, even on a screen of 1024 pixels.
const FEW: i32 = 4;

impl Bar {
    fn start(class: &str) -> Bar {
        let (tell, told) = mpsc::channel();
        let class = class.to_string();
        std::thread::spawn(move || unsafe {
            let name = wide(&class);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: PCWSTR(name.as_ptr()), ..Default::default() });
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: w!("TrayNotifyWnd"), ..Default::default() });
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), 48);
            let y = GetSystemMetrics(SM_CYSCREEN) - h;
            let make = |class: PCWSTR, x: i32, w: i32, parent: HWND| CreateWindowExW(Default::default(), class, w!("app"), WS_CHILD | if class == w!("BUTTON") { WINDOW_STYLE(0) } else { WS_VISIBLE }, x, 0, w, h, Some(parent), None, None, None).unwrap();
            let bar = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, PCWSTR(name.as_ptr()), None, WS_POPUP | WS_CLIPCHILDREN, 0, y, w, h, None, None, None, None).unwrap();
            make(w!("TrayNotifyWnd"), w - TRAY, TRAY, bar);
            let buttons = (0..60).map(|_| make(w!("BUTTON"), 0, APP, bar).0 as usize).collect();
            let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
            tell.send(Bar { hwnd: bar.0 as usize, buttons, w, h, y }).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
        told.recv().unwrap()
    }
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    /// So many buttons, in the middle or from the left.
    fn apps(&self, n: i32, left: bool) {
        let from = if left { 0 } else { ((self.w - n * APP) / 2).min(self.w - TRAY - n * APP).max(0) };
        for (i, b) in self.buttons.iter().enumerate() {
            let i = i as i32;
            let shown = if i < n { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            let _ = unsafe { SetWindowPos(HWND(*b as *mut _), None, from + i * APP, 0, APP, self.h, SWP_NOACTIVATE | SWP_NOZORDER | shown) };
        }
    }
    fn slide(&self, away: bool) {
        let to = if away { self.y + self.h - 2 } else { self.y };
        let _ = unsafe { SetWindowPos(self.hwnd(), None, 0, to, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE) };
    }
    fn end(&self) {
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        wait("the taskbar to go", || !unsafe { IsWindow(Some(self.hwnd())) }.as_bool());
    }
}
impl Drop for Bar {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Left, top, right, bottom; None while it's hidden.
fn place(h: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { (IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok()).then_some((r.left, r.top, r.right, r.bottom)) }
}

struct Run {
    g: Gateway,
    n: Notch,
    bar: Bar,
}
impl Run {
    fn new(name: &str, state: &str, notch: &str, widget: &str, apps: i32, left: bool) -> Run {
        let class = format!("claude-nonstop test bar {name}");
        let bar = Bar::start(&class);
        bar.apps(apps, left);
        let g = Gateway::start(&with_widget(state, notch, widget));
        let n = Notch::start_with(Some(&g), &["--bar", &class, "--scale", "1"]);
        Run { g, n, bar }
    }
    fn widget(&self) -> HWND {
        window_of(self.n.id(), "claude-nonstop widget")
    }
    fn at(&self) -> Option<(i32, i32, i32, i32)> {
        place(self.widget())
    }
    #[track_caller]
    fn stands_at(&self, x: i32) {
        let from = std::time::Instant::now();
        while self.at().is_none_or(|p| p.0 != x) {
            assert!(from.elapsed().as_secs() < 8, "the widget should stand at {x}, not {:?}", self.at());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    fn click(&self) {
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            unsafe { SendMessageW(self.widget(), m, Some(WPARAM(0)), Some(LPARAM(20 << 16 | 30))) };
        }
    }
    /// The open panel, seen by the window that feels the pointer there.
    fn panel(&self) -> Option<(i32, i32, i32, i32)> {
        place(touch_window(self.n.id())).filter(|p| p.2 - p.0 == 384)
    }
}

const OFF: &str = r#","on":false"#;

#[test]
fn finds_its_place_and_makes_room() {
    let r = Run::new("room", "working", OFF, "", FEW, false);
    // Beside the notification area, 8 from it, in the middle of the bar.
    let x = r.bar.w - TRAY - 8 - 66;
    r.stands_at(x);
    assert_eq!(r.at().unwrap(), (x, r.bar.y + 4, x + 66, r.bar.y + 44));
    // Apps up to the notification area: it goes.
    r.bar.apps((r.bar.w - TRAY) / APP, true);
    wait("the widget to make room", || r.at().is_none());
    r.bar.apps(FEW, true);
    r.stands_at(x);
    // On the left it stands after the buttons, or at the very end when they're centred.
    r.g.send(&with_widget("working", OFF, r#","side":"left","look":"all""#));
    r.stands_at(FEW * APP + 8);
    assert_eq!(r.at().map(|p| p.2 - p.0), Some(122));
    r.bar.apps(FEW, false);
    r.stands_at(8);
    // The bar hides itself, and comes back.
    r.bar.slide(true);
    wait("the widget to go with the bar", || r.at().is_none());
    r.bar.slide(false);
    r.stands_at(8);
    // Switched off.
    r.g.send(&snapshot("working", OFF));
    wait("the widget to be off", || r.at().is_none());
}

#[test]
fn comes_back_when_the_taskbar_is_started_anew() {
    let mut r = Run::new("anew", "idle", OFF, "", FEW, false);
    let x = r.bar.w - TRAY - 74;
    r.stands_at(x);
    r.bar.end();
    r.bar = Bar::start("claude-nonstop test bar anew");
    r.bar.apps(FEW, false);
    let _ = unsafe { ShowWindow(r.widget(), SW_HIDE) };
    // What Explorer tells every window once its taskbar is there. Only ours hears it here.
    unsafe {
        let anew = RegisterWindowMessageW(w!("TaskbarCreated"));
        PostMessageW(Some(touch_window(r.n.id())), anew, WPARAM(0), LPARAM(0)).unwrap();
    }
    r.stands_at(x);
}

#[test]
fn a_click_opens_the_panel_above_it_or_the_app() {
    let r = Run::new("click", "working", OFF, "", FEW, false);
    r.stands_at(r.bar.w - TRAY - 74);
    r.click();
    wait("the panel", || r.panel().is_some());
    let p = r.panel().unwrap();
    assert!(p.3 <= r.bar.y && p.3 >= r.bar.y - 12, "right above the taskbar: {p:?}");
    assert!(p.2 <= r.bar.w && (p.0..p.2).contains(&r.at().unwrap().0), "over the widget: {p:?}");
    r.click();
    wait("the panel to close", || r.panel().is_none());
    // Its buttons work there as well.
    r.click();
    wait("the panel again", || r.panel().is_some());
    let t = touch_window(r.n.id());
    for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        unsafe { SendMessageW(t, m, Some(WPARAM(0)), Some(LPARAM((6 + 415) << 16 | (6 + 40)))) };
    }
    wait("the switch to be used", || r.g.asked.lock().unwrap().iter().any(|a| a.starts_with("PUT /api/pin")));
    r.click();
    wait("the panel to close", || r.panel().is_none());
    r.g.send(&with_widget("working", OFF, r#","click":"app""#));
    assert!(soon(|| {
        r.click();
        r.g.asked.lock().unwrap().iter().any(|a| a.starts_with("POST /api/app-link"))
    }));
    assert!(r.panel().is_none());
}

#[test]
fn opens_by_itself_when_claude_needs_you_but_only_without_the_notch() {
    let r = Run::new("needs", "working", OFF, "", FEW, false);
    r.stands_at(r.bar.w - TRAY - 74);
    r.g.send(&with_widget("needs", OFF, ""));
    wait("the panel to open by itself", || r.panel().is_some());
    r.g.send(&with_widget("working", OFF, ""));
    wait("the panel to go once it's answered", || r.panel().is_none());
    // Not when it isn't wanted.
    r.g.send(&with_widget("working", OFF, r#","popUp":false"#));
    r.g.send(&with_widget("needs", OFF, r#","popUp":false"#));
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(r.panel().is_none());
    // And with both on, only the notch announces it.
    r.g.send(&with_widget("working", "", ""));
    r.g.send(&with_widget("needs", "", ""));
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(r.panel().is_none());
}
