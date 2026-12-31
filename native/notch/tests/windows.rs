//! The notch on Windows, against a stand-in for the gateway. The pointer and the lock screen are
//! played with messages, so nobody's mouse is moved.
#![cfg(windows)]

mod common;
use common::*;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

const DOWN: u32 = WM_LBUTTONDOWN;
const UP: u32 = WM_LBUTTONUP;

/// The window that feels the pointer: as large as what's shown, or hidden when nothing is.
struct Touch(HWND);

fn touch_of(pid: u32) -> Touch {
    Touch(touch_window(pid))
}

impl Touch {
    fn area(&self) -> Option<(i32, i32, i32, i32)> {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.0, &mut r);
            IsWindowVisible(self.0).as_bool().then_some((r.left, r.top, r.right - r.left, r.bottom - r.top))
        }
    }
    fn size(&self) -> Option<(i32, i32)> {
        self.area().map(|(_, _, w, h)| (w, h))
    }
    /// A mouse message at a place on the screen.
    fn mouse(&self, message: u32, x: i32, y: i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.0, &mut r);
            let at = ((y - r.top) as u16 as isize) << 16 | (x - r.left) as u16 as isize;
            let _ = SendMessageW(self.0, message, Some(WPARAM(0)), Some(LPARAM(at)));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    fn tell(&self, message: u32, w: usize) {
        unsafe { SendMessageW(self.0, message, Some(WPARAM(w)), Some(LPARAM(0))) };
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn scale() -> f32 {
    // The test isn't told about scaling, so Windows gives it sizes as if there were none.
    1.0
}

fn started(state: &str, notch: &str) -> (Gateway, Notch, Touch) {
    let g = Gateway::start(&snapshot(state, notch));
    let n = Notch::start(Some(&g));
    wait("its window", || !touch_of(n.id()).0.is_invalid());
    let t = touch_of(n.id());
    (g, n, t)
}

#[test]
fn shows_what_the_gateway_says_and_comes_back_when_it_restarts() {
    let (g, n, t) = started("idle", "");
    wait("the closed notch", || t.size() == Some(((72.0 * scale()) as i32, (28.0 * scale()) as i32)));
    g.send(&snapshot("working", r#","numbers":true"#));
    wait("the number next to it", || t.size() == Some((106, 28)));
    g.send(&snapshot("working", r#","edge":"left""#));
    wait("the left edge", || t.area().is_some_and(|(x, _, w, h)| (x, w, h) == (0, 28, 72)));
    g.send(&snapshot("working", r#","hiddenUntil":4102444800000"#));
    wait("it to go while it's hidden", || t.area().is_none());
    // The gateway goes away, and a new one starts on another port: found by its file alone.
    g.stop();
    let new = Gateway::start(&snapshot("idle", r#","edge":"right""#));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(new.watchers(), 0);
    tell(&n.home, &new);
    wait("the new gateway", || new.watchers() == 1);
    wait("the right edge", || t.area().is_some_and(|(x, _, w, _)| w == 28 && x > 100));
}

#[test]
fn is_dragged_to_another_edge_and_stays_there() {
    let (g, _n, t) = started("idle", "");
    wait("the closed notch", || t.size() == Some((72, 28)));
    let (x, y, w, h) = t.area().unwrap();
    let (cx, cy) = (x + w / 2, y + h / 2);
    // Windows takes the capture away when it notices that no real button is down, which ends the
    // drag. That's the test's trouble only, so it may try again.
    let turned = (0..5).any(|_| {
        wait("it to stand at the top", || t.size() == Some((72, 28)));
        t.mouse(DOWN, cx, cy);
        t.mouse(WM_MOUSEMOVE, cx + 3, cy + 2);
        assert_eq!(t.size(), Some((72, 28)), "a small move is still a click");
        t.mouse(WM_MOUSEMOVE, 60, 300);
        let turned = soon(|| t.size() == Some((28, 72)));
        t.mouse(UP, 60, 300);
        turned
    });
    assert!(turned, "turned for the edge it's nearest to");
    wait("the setting to be kept", || g.asked.lock().unwrap().iter().any(|a| a.starts_with("PATCH /api/settings")));
    let asked = g.asked.lock().unwrap().iter().find(|a| a.starts_with("PATCH")).unwrap().clone();
    assert!(asked.contains(r#""edge":"left""#) && asked.contains(r#""at":0."#), "{asked}");
    assert_eq!(t.area().unwrap().0, 0);
}

#[test]
fn is_gone_while_the_screen_is_locked() {
    let (_g, _n, t) = started("needs", "");
    wait("the closed notch", || t.size() == Some((72, 28)));
    t.tell(WM_WTSSESSION_CHANGE, 7);
    wait("it to go", || t.area().is_none());
    t.tell(WM_WTSSESSION_CHANGE, 8);
    wait("it to come back", || t.size() == Some((72, 28)));
}

#[test]
fn drops_down_over_an_app_for_five_seconds_when_claude_needs_you() {
    // An app's window under the notch: small, at the top, for a few seconds.
    let under = std::thread::spawn(|| unsafe {
        extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let class = w!("claude-nonstop test app");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
        let middle = GetSystemMetrics(SM_CXSCREEN) / 2;
        let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class, None, WS_POPUP, middle - 100, 0, 200, 40, None, None, None, None).unwrap();
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        SetTimer(Some(h), 1, 11_000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() && m.message != WM_TIMER {
            DispatchMessageW(&m);
        }
        let _ = DestroyWindow(h);
    });
    std::thread::sleep(Duration::from_millis(300));
    let shrink = r#","over":"shrink""#;
    let (g, _n, t) = started("working", shrink);
    wait("the thin line", || t.size() == Some((56, 8)));
    g.send(&snapshot("needs", shrink));
    wait("it to drop down", || t.size() == Some((72, 28)));
    let from = std::time::Instant::now();
    wait("it to go back", || t.size() == Some((56, 8)));
    let took = from.elapsed().as_secs_f32();
    assert!((4.0..6.0).contains(&took), "after {took} s");
    g.send(&snapshot("needs", r#","over":"hide""#));
    wait("it to hide", || t.area().is_none());
    under.join().unwrap();
}

/// The open panel feels the pointer a little beyond its edges.
const OPEN: Option<(i32, i32)> = Some((372 + 12, 440 + 12));

fn opened(state: &str, notch: &str) -> (Gateway, Notch, Touch) {
    let (g, n, t) = started(state, notch);
    wait("the closed notch", || t.size() == Some((72, 28)));
    let (x, y, w, h) = t.area().unwrap();
    t.mouse(DOWN, x + w / 2, y + h / 2);
    t.mouse(UP, x + w / 2, y + h / 2);
    wait("the panel", || t.size() == OPEN);
    (g, n, t)
}

/// Presses and releases on a place in the panel, in the design's units.
/// Puts the notch on the side of the top edge where the real pointer isn't. A panel that opens
/// under it rightly stays open, and nobody's pointer is moved for a test.
fn away_from_the_pointer() -> &'static str {
    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    if p.x > unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2 { r#","at":0.0"# } else { r#","at":1.0"# }
}
fn press(t: &Touch, x: i32, y: i32) {
    let (left, top, _, _) = t.area().unwrap();
    t.mouse(DOWN, left + 6 + x, top + 6 + y);
    t.mouse(UP, left + 6 + x, top + 6 + y);
}

fn asked(g: &Gateway, what: &str) {
    wait(what, || g.asked.lock().unwrap().iter().any(|a| a.trim() == what));
}

#[test]
fn the_panel_opens_on_a_click_and_what_is_pressed_in_it_happens() {
    let (g, _n, t) = opened("working", away_from_the_pointer());
    // Studio, the third account.
    press(&t, 14 + 2 * 69 + 33, 330);
    asked(&g, r#"PUT /api/pin {"type":"account","id":"studio"}"#);
    // The switch is on: off means the line in use stays.
    press(&t, 40, 415);
    asked(&g, r#"PUT /api/pin {"type":"account","id":"main"}"#);
    press(&t, 190, 415);
    asked(&g, "POST /api/checks {}");
    // Pressed on one thing and released on another: neither.
    let before = g.asked.lock().unwrap().len();
    let (left, top, _, _) = t.area().unwrap();
    t.mouse(DOWN, left + 6 + 47, top + 6 + 330);
    t.mouse(UP, left + 6 + 190, top + 6 + 415);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(g.asked.lock().unwrap().len(), before);
    // The pointer isn't really there, so Windows says at once that it left. A moment later the
    // panel closes.
    t.mouse(WM_MOUSEMOVE, left + 100, top + 100);
    wait("it to close", || t.size() == Some((72, 28)));
}

#[test]
fn the_keyboard_moves_through_the_panel_and_closes_it() {
    let (g, _n, t) = opened("needs", "");
    let key = |k: usize| t.tell(WM_KEYDOWN, k);
    const TAB: usize = 9;
    const ENTER: usize = 13;
    const ESCAPE: usize = 27;
    key(TAB);
    key(TAB);
    // No session has a window here, so the accounts come first: the second one is Work.
    key(ENTER);
    asked(&g, r#"PUT /api/pin {"type":"account","id":"work"}"#);
    key(ESCAPE);
    wait("it to close", || t.size() == Some((72, 28)));
}

#[test]
fn a_screen_reader_finds_every_part_of_the_panel_and_can_use_it() {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::UI::Accessibility::*;
    let (g, _n, t) = opened("working", "");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let root = uia.ElementFromHandle(t.0).unwrap();
        let all = root.FindAll(TreeScope_Children, &uia.CreateTrueCondition().unwrap()).unwrap();
        let parts: Vec<IUIAutomationElement> = (0..all.Length().unwrap()).map(|i| all.GetElement(i).unwrap()).collect();
        let names: Vec<String> = parts.iter().map(|p| p.CurrentName().unwrap().to_string()).collect();
        assert!(names[0].starts_with("Main account, Working. 81% session resets"), "{names:?}");
        for want in ["api-server: Editing router.js", "Use Studio, 100%", "Sign in to Side projects", "Switch for me", "Open app"] {
            assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
        }
        let named = |n: &str| &parts[names.iter().position(|x| x == n).unwrap()];
        assert_eq!(named("Switch for me").CurrentControlType().unwrap(), UIA_ButtonControlTypeId);
        let toggle: IUIAutomationTogglePattern = named("Switch for me").GetCurrentPattern(UIA_TogglePatternId).unwrap().cast().unwrap();
        assert_eq!(toggle.CurrentToggleState().unwrap(), ToggleState_On);
        let place = named("Use Studio, 100%").CurrentBoundingRectangle().unwrap();
        let (left, top, w, h) = t.area().unwrap();
        assert!(place.left > left && place.right < left + w && place.top > top && place.bottom < top + h, "{place:?}");
        let press: IUIAutomationInvokePattern = named("Use Studio, 100%").GetCurrentPattern(UIA_InvokePatternId).unwrap().cast().unwrap();
        press.Invoke().unwrap();
    }
    asked(&g, r#"PUT /api/pin {"type":"account","id":"studio"}"#);
}

#[test]
fn the_panel_shows_new_numbers_and_never_opens_over_full_screen_or_a_locked_one() {
    let (g, _n, t) = opened("working", "");
    for state in ["needs", "limit", "idle", "thinking", "offline"] {
        g.send(&snapshot(state, ""));
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(t.size(), OPEN, "{state}");
    }
    t.tell(WM_WTSSESSION_CHANGE, 7);
    wait("it to go", || t.area().is_none());
    // The gateway goes away while it's open: it says so, and doesn't fall over.
    t.tell(WM_WTSSESSION_CHANGE, 8);
    wait("it to come back", || t.area().is_some());
    g.stop();
    std::thread::sleep(Duration::from_millis(400));
    assert!(t.area().is_some());
}

#[test]
fn a_second_start_does_nothing_and_quit_ends_the_first() {
    let (_g, mut n, _t) = started("idle", "");
    let run = |args: &[&str]| std::process::Command::new(NOTCH).args(args).env("CLAUDE_NONSTOP_HOME", &n.home).status().unwrap();
    assert!(run(&[]).success());
    assert!(n.child.try_wait().unwrap().is_none(), "the first one runs on");
    assert!(run(&["--quit"]).success());
    wait("it to end", || n.child.try_wait().unwrap().is_some());
}

#[test]
fn after_an_update_the_new_one_takes_over() {
    let (g, mut n, _t) = started("idle", "");
    let mut new = std::process::Command::new(NOTCH).arg("--replace").env("CLAUDE_NONSTOP_HOME", &n.home).spawn().unwrap();
    wait("the old one to end", || n.child.try_wait().unwrap().is_some());
    wait("the new one's window", || !touch_of(new.id()).0.is_invalid() && touch_of(new.id()).area().is_some());
    // Both switched off: it ends by itself.
    g.send(&snapshot("idle", r#","on":false"#));
    wait("it to end when switched off", || new.try_wait().unwrap().is_some());
    let said = std::process::Command::new(NOTCH).arg("--version").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), format!("claude-nonstop-notch {}", env!("CARGO_PKG_VERSION")));
}
