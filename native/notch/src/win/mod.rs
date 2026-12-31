//! The notch on Windows: one thread that sleeps in GetMessage, and one that sleeps reading the
//! gateway's stream.

mod access;
mod bar;
mod compose;
mod face;
mod open;
mod sessions;
mod system;
mod under;
mod vault;

use gate::News;
use crate::options::Options;
use compose::{Composer, PICTURES};
use face::{Face, Look};
use notch_core::draw;
use notch_core::json::{quote, Json};
use notch_core::model::{example, Clock, Edge, Look as WidgetLook, NotchSettings, Snapshot, State, WidgetSettings};
use notch_core::motion;
use notch_core::panel::{self, Action, Body};
use notch_core::place::{self, Area, Shown, Situation};
use notch_core::widget::{self, View};
use open::{Frame, Open};
use std::collections::HashMap;
use std::cell::RefCell;
use system::{Screen, WallClock};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WAIT_TIMEOUT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS};
use windows::Win32::System::Recovery::{RegisterApplicationRestart, RESTART_NO_PATCH, RESTART_NO_REBOOT};
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SendInput, SetCapture, TrackMouseEvent, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

const TOUCH: PCWSTR = w!("claude-nonstop notch");
/// From the thread that listens to the gateway; the text's address travels with it.
const NEWS: u32 = WM_APP + 1;
const GONE: u32 = WM_APP + 2;
const UNDER: u32 = WM_APP + 3;

// One-shot timers, by name.
const REST: usize = 1;
const DROP: usize = 3;
const CHANGE: usize = 4;
const SETTLED: usize = 5;
const NEXT: usize = 6;
const QUIET: usize = 7;
const LEAVE: usize = 8;
const SHUT: usize = 9;
const CLOCK: usize = 10;
const SEEN: usize = 11;
const BAR: usize = 12;
const ALONE: usize = 13;

/// The shortcut that opens the panel: Windows + Alt + C.
const SHORTCUT: i32 = 1;

/// What happened, to be dealt with once Windows has finished telling it. A window procedure
/// can be called in the middle of our own calls, so it only takes notes.
enum Event {
    News(Option<String>),
    /// Something under the notch changed; true when the window in front only moved.
    Under(bool),
    Move(i32, i32),
    Left,
    Press(i32, i32),
    Release(i32, i32),
    Menu(i32, i32),
    PressRight,
    LostCapture,
    Key(u32, bool),
    /// The shortcut was pressed.
    Shortcut,
    /// Another window has the keyboard now.
    Unfocused,
    /// A screen reader used an element.
    Use(usize),
    Timer(usize),
    Screen,
    Wishes,
    Locked(bool),
    Display(bool),
    Saver(bool),
    /// Something on the taskbar moved, and what's on it now.
    BarMoved,
    BarTaken(Option<bar::Taken>),
    /// Explorer has started again.
    BarAnew,
    /// The pointer is on the widget, or has left it.
    BarPoint(bool),
    BarClick,
    BarMenu(i32, i32),
    TrayClick(bar::Click),
    Quit,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static HAND: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
    /// A look is on its way: Some(true) when a window only moved.
    static LOOKING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static DISPATCHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What Windows sends everybody when Explorer has started again.
    static ANEW: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The button went down on the widget.
    static BAR_PRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn note(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
    // Windows tells some things (the screen was locked, say) from inside GetMessage, which then
    // sleeps on. A message of our own gets us out of it.
    if !DISPATCHING.get() {
        let _ = unsafe { PostMessageW(Some(HAND.get()), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

extern "system" fn picture_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

extern "system" fn touch_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        let _ = unsafe { ClientToScreen(h, &mut p) };
        (p.x, p.y)
    };
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = at();
            note(Event::Move(x, y));
        }
        // WM_MOUSELEAVE
        0x02A3 => note(Event::Left),
        WM_LBUTTONDOWN => {
            let (x, y) = at();
            note(Event::Press(x, y));
        }
        WM_LBUTTONUP => {
            let (x, y) = at();
            note(Event::Release(x, y));
        }
        WM_RBUTTONDOWN => note(Event::PressRight),
        WM_RBUTTONUP => {
            let (x, y) = at();
            note(Event::Menu(x, y));
        }
        WM_CAPTURECHANGED => note(Event::LostCapture),
        WM_TIMER => {
            // Each one is for one moment, never a rhythm.
            let _ = unsafe { KillTimer(Some(h), w.0) };
            note(Event::Timer(w.0));
        }
        NEWS => note(Event::News(Some(*unsafe { Box::from_raw(l.0 as *mut String) }))),
        GONE => note(Event::News(None)),
        UNDER => note(Event::Under(LOOKING.take() == Some(true))),
        bar::MOVED => note(Event::BarMoved),
        bar::TAKEN => note(Event::BarTaken(bar::taken(l))),
        bar::TRAY => {
            if let Some(c) = bar::click(w, l) {
                note(Event::TrayClick(c));
            }
        }
        _ if m == ANEW.get() && m != 0 => note(Event::BarAnew),
        WM_DPICHANGED | WM_DISPLAYCHANGE => note(Event::Screen),
        WM_SETTINGCHANGE => note(Event::Wishes),
        // WTS_SESSION_LOCK and _UNLOCK
        WM_WTSSESSION_CHANGE if w.0 == 7 || w.0 == 8 => note(Event::Locked(w.0 == 7)),
        // The computer was asleep, and timers don't count that.
        WM_POWERBROADCAST if w.0 as u32 == PBT_APMRESUMEAUTOMATIC => gate::door::look(),
        WM_POWERBROADCAST if w.0 as u32 == PBT_POWERSETTINGCHANGE => {
            let s = unsafe { &*(l.0 as *const POWERBROADCAST_SETTING) };
            if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                note(Event::Display(s.Data[0] != 0));
            } else if s.PowerSetting == GUID_POWER_SAVING_STATUS {
                note(Event::Saver(s.Data[0] != 0));
            }
        }
        WM_KEYDOWN => {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
            note(Event::Key(w.0 as u32, unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0));
        }
        WM_HOTKEY => note(Event::Shortcut),
        WM_ACTIVATE if w.0 as u32 & 0xFFFF == WA_INACTIVE => note(Event::Unfocused),
        access::USE => note(Event::Use(w.0)),
        WM_GETOBJECT => {
            if let Some(answer) = access::answer(h, w, l) {
                return answer;
            }
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        WM_CLOSE => note(Event::Quit),
        WM_DESTROY => {}
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(if m == WM_POWERBROADCAST { 1 } else { 0 })
}

/// The widget's window over the taskbar: it only feels the pointer.
extern "system" fn bar_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            note(Event::BarPoint(true));
        }
        0x02A3 => {
            BAR_PRESSED.set(false);
            note(Event::BarPoint(false));
        }
        WM_LBUTTONDOWN => BAR_PRESSED.set(true),
        WM_LBUTTONUP => {
            if BAR_PRESSED.replace(false) {
                note(Event::BarClick);
            }
        }
        WM_RBUTTONUP => {
            let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = unsafe { ClientToScreen(h, &mut p) };
            note(Event::BarMenu(p.x, p.y));
        }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(0)
}

struct App {
    composer: Composer,
    face: Face,
    touch: HWND,
    under: under::Watch,
    /// Whether the window in front touched the notch, and filled the screen, at the last look.
    front: (bool, bool),
    clock: WallClock,
    options: Options,
    snapshot: Snapshot,
    /// The gateway answers.
    connected: bool,
    set: NotchSettings,
    sit: Situation,
    screen: Screen,
    shown: Shown,
    place: Area,
    still: bool,
    saver: bool,
    locked: bool,
    display_off: bool,
    /// Where the pointer rests, waiting for the notch to open.
    rest: Option<(i32, i32)>,
    /// Where the button went down, and whether it has moved since.
    press: Option<(i32, i32)>,
    tracking: bool,
    /// The open panel, while there is one.
    panel: Option<Open>,
    /// It was opened by the keyboard: which element has it, and which window had it before.
    keyboard: Option<Option<usize>>,
    before: HWND,
    /// Which element the pointer is on.
    under_pointer: Option<usize>,
    /// The windows of the sessions, found when the panel opened.
    windows: HashMap<String, HWND>,
    /// The session whose permission prompt is in front of the person.
    looking_at: Option<String>,
    bar: bar::Bar,
    widget: WidgetSettings,
    /// The open panel stands above the taskbar, not at the notch.
    above: bool,
    /// It opened by itself, and nobody has touched it yet.
    alone: bool,
    /// Which window was in front when it was clicked open.
    front_then: HWND,
    /// The taskbar is light. And whether Windows shows things through each other.
    light: bool,
    clear: bool,
    /// The pointer is let through to the window beneath until it has left.
    through: bool,
    demo_step: usize,
}

const DEMO: [(State, u32); 8] = [(State::Thinking, 5), (State::Working, 5), (State::Needs, 9), (State::Working, 4), (State::Idle, 5), (State::Thinking, 3), (State::Limit, 9), (State::Offline, 5)];

impl App {
    fn new(inst: HINSTANCE, touch: HWND, over_bar: HWND, options: Options) -> Result<App> {
        let composer = Composer::new(inst)?;
        let composer_too = composer.clone();
        let mut app = App {
            face: Face::new(&composer)?,
            composer,
            touch,
            // Told in the middle of GetMessage, so it takes a message of our own to get out of it.
            // One look for however many reports come at once.
            under: under::Watch::start(|only_moved| {
                let waiting = LOOKING.get();
                if waiting.is_none() || (waiting == Some(true) && !only_moved) {
                    LOOKING.set(Some(only_moved));
                }
                if waiting.is_none() {
                    let _ = unsafe { PostMessageW(Some(HAND.get()), UNDER, WPARAM(0), LPARAM(0)) };
                }
            }),
            front: (false, false),
            clock: WallClock,
            snapshot: Snapshot::default(),
            connected: false,
            set: NotchSettings::default(),
            sit: Situation::default(),
            screen: system::screen(),
            shown: Shown::Nothing,
            place: Area::default(),
            still: system::wants_still(),
            saver: false,
            locked: false,
            display_off: false,
            rest: None,
            press: None,
            tracking: false,
            panel: None,
            keyboard: None,
            before: HWND::default(),
            under_pointer: None,
            windows: HashMap::new(),
            looking_at: None,
            bar: bar::Bar::new(&composer_too, over_bar, options.bar.clone().unwrap_or_else(|| "Shell_TrayWnd".into())),
            widget: WidgetSettings::default(),
            above: false,
            alone: false,
            front_then: HWND::default(),
            light: system::light_taskbar(),
            clear: system::shows_through(),
            through: false,
            demo_step: 0,
            options,
        };
        if app.options.demo.is_some() {
            app.demo();
        }
        Ok(app)
    }

    fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.touch), id, ms, None) };
    }
    fn no_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.touch), id) };
    }

    /// Made-up data for `--demo`.
    fn demo(&mut self) {
        let fixed = self.options.demo.flatten();
        let (state, seconds) = fixed.map_or(DEMO[self.demo_step % DEMO.len()], |s| (s, 0));
        let mut s = example(state, self.clock.now());
        s.notch.edge = self.options.edge.unwrap_or(if self.set == NotchSettings::default() { Edge::Top } else { self.set.edge });
        s.notch.at = self.set.at;
        s.notch.thin = self.options.thin;
        s.notch.numbers = self.options.numbers;
        s.notch.over = self.options.over.unwrap_or_default();
        s.notch.on = !self.options.no_notch;
        s.widget = WidgetSettings { on: self.options.widget.is_some() || self.options.tray, look: self.options.widget.unwrap_or_default(), numbers: self.options.numbers, left: self.options.left, tray: self.options.tray, ..Default::default() };
        self.connected = true;
        self.take(s);
        if fixed.is_none() {
            self.timer(NEXT, seconds * 1000);
        }
    }

    /// Something new from the gateway.
    fn take(&mut self, s: Snapshot) {
        let loud = s.state != self.snapshot.state && s.state.loud();
        let calm = s.state != self.snapshot.state && !s.state.loud();
        let needs = s.state == State::Needs && s.state != self.snapshot.state;
        if !self.sit.dragging {
            self.set = s.notch.clone();
        }
        self.widget = s.widget.clone();
        self.snapshot = s;
        if loud {
            // Seen for a while, even over an app.
            self.sit.dropped = true;
            self.timer(DROP, 5000);
        } else if calm {
            self.sit.dropped = false;
            self.no_timer(DROP);
        }
        self.wait_for_changes();
        self.redraw_panel();
        self.look();
        self.watch_permission();
        if needs && self.widget.on && self.widget.pop_up && !self.notch_speaks() {
            self.open_from(false, true);
            if self.sit.open {
                self.alone = true;
                self.timer(ALONE, 10_000);
            }
        } else if calm && self.alone {
            self.close();
        }
    }

    /// With both on, only the notch announces something.
    fn notch_speaks(&self) -> bool {
        self.set.on && self.set.hidden_until.is_none_or(|t| t <= self.clock.now())
    }

    /// Claude Code doesn't say when a permission prompt is answered. If its terminal has been in
    /// front for five seconds, it was, or the person is on it: the gateway is told.
    fn watch_permission(&mut self) {
        let waiting = self.snapshot.sessions.iter().find(|s| s.state == State::Needs && s.pid.is_some());
        let front = waiting.filter(|s| {
            let front = unsafe { GetForegroundWindow() };
            !front.is_invalid() && s.pid.and_then(sessions::find) == Some(front)
        });
        let id = front.map(|s| s.id.clone());
        if id != self.looking_at {
            match id {
                Some(_) => self.timer(SEEN, 5000),
                None => self.no_timer(SEEN),
            }
            self.looking_at = id;
        }
    }

    /// One timer for the next moment something on the closed notch changes by itself: usage
    /// that resets, or the end of "Hide for an hour".
    fn wait_for_changes(&self) {
        let now = self.clock.now();
        let next = [self.snapshot.next_change(now), self.set.hidden_until.filter(|t| *t > now)].into_iter().flatten().min();
        match next {
            Some(t) => self.timer(CHANGE, (t - now + 500).clamp(1000, 24 * 86_400_000) as u32),
            None => self.no_timer(CHANGE),
        }
    }

    fn scale(&self) -> f32 {
        self.options.scale.unwrap_or(self.screen.scale)
    }

    /// Where the closed notch stands at full size.
    fn icons_place(&self) -> Area {
        let size = place::closed_px(&self.set, false, self.scale());
        place::spot(self.screen.free, self.set.edge, self.set.at, size, size)
    }
    fn thin_place(&self) -> Area {
        place::spot(self.screen.free, self.set.edge, self.set.at, place::closed_px(&self.set, false, self.scale()), place::closed_px(&self.set, true, self.scale()))
    }

    /// Looks at what's under the notch, then shows what fits.
    fn look(&mut self) {
        if !(self.set.on || self.widget.on) || self.locked || self.display_off {
            self.under.rest();
            return self.update(true);
        }
        self.under.follow_front();
        self.sit.full_screen = under::full_screen(self.screen.all);
        self.sit.covered = self.set.on && under::covered(self.icons_place());
        self.update(true);
    }

    fn update(&mut self, gently: bool) {
        self.sit.away = self.locked || self.display_off;
        if self.sit.open && (self.sit.away || self.sit.full_screen) {
            self.sit.open = false;
            self.lower(false);
        }
        // A panel above the taskbar is nothing to the notch.
        let sit = Situation { open: self.sit.open && !self.above, ..self.sit };
        let shown = place::shown(&sit, &self.set, self.clock.now());
        let state = if self.connected { self.snapshot.state } else { State::Offline };
        let left = self.snapshot.left();
        let look = Look {
            shown,
            state,
            edge: self.set.edge,
            left: (left.0.round() as i32, left.1.round() as i32),
            number: self.set.numbers.then(|| self.snapshot.number(&self.clock)),
            moving: place::moving(shown, self.still || self.saver),
            scale: self.scale(),
            icons: self.icons_place(),
            thin: self.thin_place(),
        };
        self.place = match shown {
            Shown::Open => self.panel_place(),
            Shown::Thin => look.thin,
            _ => look.icons,
        };
        let changed = shown != self.shown;
        let gently = gently && !self.still;
        let target = self.place;
        if shown == Shown::Open && self.panel.is_none() {
            // Under the panel the closed notch stays as it is until the panel covers it.
            let closed = draw::closed(look.state, look.edge, (look.left.0 as f32, look.left.1 as f32), look.number.as_deref(), look.scale);
            self.open_panel(closed, gently);
        } else if self.shown == Shown::Open && shown != Shown::Open {
            // What comes back is there already, behind the panel that shrinks into it.
            let _ = self.face.show(look, false);
            if let Some(p) = &self.panel {
                let ms = p.play(false, motion::CLOSE, target).unwrap_or(0);
                self.timer(SHUT, if gently { ms } else { 10 });
            }
        } else if shown != Shown::Open {
            let _ = self.face.show(look, gently && (self.above || self.panel.is_none()));
        }
        self.shown = shown;
        self.show_bar();
        if self.above && self.sit.open && self.panel.is_none() {
            self.rise(gently);
        }
        self.touchable();
        if changed {
            // When the movement is over, what isn't shown any more is let go.
            self.timer(SETTLED, 700);
        }
    }

    /// The window that feels the pointer: exactly as large as what's shown, and seen by nobody.
    fn touchable(&self) {
        // To an administrator's window a press can't be passed on, so it must never land here.
        let blocked = place::lets_clicks_through(&self.sit, &self.set, self.shown) && under::front_is_out_of_reach();
        let above = self.above && self.sit.open;
        unsafe {
            if !above && (self.shown == Shown::Nothing || self.through || blocked) {
                let _ = ShowWindow(self.touch, SW_HIDE);
                return;
            }
            // The open panel has a margin: leaving it by a hair doesn't close it.
            let m = if above || self.shown == Shown::Open { (6.0 * self.scale()).round() } else { 0.0 };
            let at = if above { self.panel.as_ref().map_or_else(|| self.above_place(), |p| p.area()) } else { self.place };
            let p = Area::new(at.x - m, at.y - m, at.w + 2.0 * m, at.h + 2.0 * m);
            let _ = SetWindowPos(self.touch, Some(HWND_TOPMOST), p.x as i32, p.y as i32, p.w as i32, p.h as i32, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW);
        }
    }

    // -------------------------------------------------------------- the pointer

    fn moved(&mut self, x: i32, y: i32) {
        if !self.tracking {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.touch, dwHoverTime: 0 };
            self.tracking = unsafe { TrackMouseEvent(&mut t).is_ok() };
        }
        let far = |from: (i32, i32), by: f32| ((x - from.0) as f32).hypot((y - from.1) as f32) >= by * self.scale();
        if let Some(from) = self.press {
            if !self.sit.dragging && !self.sit.open && far(from, 6.0) {
                self.sit.dragging = true;
                self.no_timer(REST);
            }
            if self.sit.dragging {
                self.drag(x, y);
            }
            return;
        }
        if self.sit.open {
            self.no_timer(LEAVE);
            self.no_timer(ALONE);
            self.alone = false;
            self.point_at(x, y);
            return;
        }
        if self.set.click_to_open {
            return;
        }
        // It opens once the pointer rests on it, so passing over it does nothing.
        if self.rest.is_none_or(|r| far(r, 5.0)) {
            self.rest = Some((x, y));
            self.timer(REST, 320);
        }
    }

    fn drag(&mut self, x: i32, y: i32) {
        let (edge, at) = place::nearest(self.screen.free, x as f32, y as f32);
        self.set.edge = edge;
        self.set.at = at;
        self.sit.covered = false;
        self.update(false);
        // It follows the pointer, whichever way its shape is turned.
        let p = self.place;
        self.face.follow(Area::new(x as f32 - p.w / 2.0, y as f32 - p.h / 2.0, p.w, p.h));
    }

    fn pressed(&mut self, x: i32, y: i32) {
        self.no_timer(REST);
        self.rest = None;
        if place::lets_clicks_through(&self.sit, &self.set, self.shown) {
            // The press was meant for what lies beneath: step aside, and press again there.
            self.pass_on(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP);
            return;
        }
        self.press = Some((x, y));
        if !self.sit.open {
            unsafe { SetCapture(self.touch) };
        }
    }

    fn pass_on(&mut self, down: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS, up: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        // Hidden, not just see-through: a window that isn't there can't be hit, from this moment
        // on. Making it see-through takes effect too late for the press that follows. Nobody
        // sees the difference, since it shows nothing itself.
        self.through = true;
        let _ = unsafe { ShowWindow(self.touch, SW_HIDE) };
        let press = |f| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, ..Default::default() } } };
        let key = if down == MOUSEEVENTF_LEFTDOWN { VK_LBUTTON } else { VK_RBUTTON };
        // Already released again (a quick click): the whole click goes on, not half of it.
        let held = unsafe { GetAsyncKeyState(key.0 as i32) } < 0;
        // Windows passes no second press on for a button that's already down: up first, then.
        let sent = if held { vec![press(up), press(down)] } else { vec![press(down), press(up)] };
        unsafe { SendInput(&sent, size_of::<INPUT>() as i32) };
        // Nothing tells us that the pointer has left while it goes through. One look after a
        // while is enough, and another only while it's still there.
        self.timer(QUIET, 1200);
    }

    fn released(&mut self, x: i32, y: i32) {
        let Some(from) = self.press.take() else { return };
        if self.sit.open {
            // Pressed and released on the same element: used.
            let at = self.panel.as_ref().and_then(|p| Some((p.element_at(from.0, from.1)?, p.element_at(x, y)?)));
            if let Some((a, b)) = at.filter(|(a, b)| a == b) {
                let _ = b;
                self.use_element(a);
            }
            return;
        }
        let _ = unsafe { ReleaseCapture() };
        if !self.sit.dragging {
            return self.open(false);
        }
        self.sit.dragging = false;
        let (edge, at) = place::nearest(self.screen.free, x as f32, y as f32);
        self.set.edge = edge;
        self.set.at = at;
        self.face.follow_no_more();
        self.look();
        self.save(&format!("{{\"notch\":{{\"edge\":{},\"at\":{at:.4}}}}}", quote(edge.name())));
    }

    /// Keeps a setting: the gateway writes it down and tells everybody, us included.
    fn save(&self, body: &str) {
        self.ask("PATCH", "/api/settings", body.to_string());
    }

    /// A small request, on a thread of its own so the screen never waits for it.
    fn ask(&self, method: &'static str, path: &'static str, body: String) {
        if self.options.demo.is_some() || (path == "/api/network" && gate::door::asleep()) {
            return;
        }
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            if let Some(a) = gate::address() {
                let _ = a.request(method, path, &body);
            }
        });
    }

    // -------------------------------------------------------------- the panel

    fn panel_place(&self) -> Area {
        let k = self.scale();
        place::spot(self.screen.free, self.set.edge, self.set.at, place::closed_px(&self.set, false, k), ((panel::W * k).round(), (panel::H * k).round()))
    }

    /// Above the taskbar, over the widget as far as the screen allows.
    fn above_place(&self) -> Area {
        let k = self.scale();
        let (w, h) = ((panel::W * k).round(), (panel::H * k).round());
        let (all, free) = (self.screen.all, self.screen.free);
        let corner = Area::new(all.x + all.w, free.y + free.h, 0.0, 0.0);
        let a = self.bar.anchor().unwrap_or(corner);
        let x = (a.x + a.w / 2.0 - w / 2.0).min(free.x + free.w - 16.0 * k - w).max(free.x + 16.0 * k);
        // Windows 10 can have its taskbar at the top.
        let y = if a.y + a.h / 2.0 > all.y + all.h / 2.0 { (a.y - 4.0 * k).min(free.y + free.h) - 10.0 * k - h } else { (a.y + a.h + 4.0 * k).max(free.y) + 10.0 * k };
        Area::new(x.round(), y.round(), w, h)
    }

    fn rise(&mut self, gently: bool) {
        self.no_timer(SHUT);
        let open = self.above_place();
        let from_below = open.y > self.screen.all.y + self.screen.all.h / 4.0;
        let frame = Frame { edge: Edge::Bottom, scale: self.scale(), closed: Area::default(), open, gently, glass: Some(self.clear && !self.saver) };
        match Open::above(&self.composer, frame, &|b| self.page(b), if from_below { 26.0 } else { -26.0 }, !(self.still || self.saver)) {
            Ok(p) => {
                let ms = p.play(true, motion::OPEN, Area::default()).unwrap_or(0);
                self.panel = Some(p);
                self.timer(SETTLED, ms.max(50));
                self.tell_screen_readers();
                self.next_minute();
            }
            Err(e) => {
                crate::log(&format!("couldn't open the panel above the taskbar: {e}"));
                self.sit.open = false;
            }
        }
    }
    /// The way back of `rise`.
    fn lower(&mut self, gently: bool) {
        if !self.above {
            return;
        }
        if let Some(p) = &self.panel {
            let ms = p.play(false, motion::CLOSE, Area::default()).unwrap_or(0);
            self.timer(SHUT, if gently && !self.still { ms } else { 10 });
        }
    }

    fn show_bar(&mut self) {
        let wish = self.widget.on.then(|| bar::Wish {
            view: View::of(&self.snapshot, self.connected, &self.widget, self.light || self.options.light, &self.clock),
            scale: self.scale(),
            screen: self.screen.all,
            left: self.widget.left,
            tray: self.widget.tray,
            moving: !(self.still || self.saver),
            away: self.sit.away || self.sit.full_screen,
            words: widget::words(&self.snapshot, self.connected, &self.clock),
        });
        if let Err(e) = self.bar.show(wish.as_ref(), self.touch) {
            crate::log(&format!("couldn't show the widget: {e}"));
        }
    }

    fn bar_clicked(&mut self, keyboard: bool) {
        if self.widget.click_opens_app {
            self.open_app();
        } else if self.sit.open {
            self.close();
        } else {
            self.open_from(keyboard, true);
        }
    }

    fn open(&mut self, by_keyboard: bool) {
        self.open_from(by_keyboard, false);
    }

    fn open_from(&mut self, by_keyboard: bool, above: bool) {
        self.rest = None;
        self.no_timer(REST);
        if self.sit.open || self.sit.full_screen || self.sit.away {
            return;
        }
        self.windows = self.snapshot.sessions.iter().filter_map(|s| Some((s.id.clone(), sessions::find(s.pid?)?))).collect();
        // One that's still closing makes room.
        self.no_timer(SHUT);
        self.panel = None;
        self.above = above;
        self.alone = false;
        self.front_then = unsafe { GetForegroundWindow() };
        self.sit.open = true;
        // Numbers nobody needed for a while are read again, now that somebody looks.
        if self.connected && self.snapshot.checked.is_none_or(|t| self.clock.now() - t > 5 * 60_000) {
            self.ask("POST", "/api/look", "{}".into());
        }
        self.keyboard = by_keyboard.then_some(None);
        self.under_pointer = None;
        self.update(true);
        if by_keyboard {
            // Only now may it take the keyboard, because the person asked for it with the keyboard.
            unsafe {
                self.before = GetForegroundWindow();
                let _ = SetForegroundWindow(self.touch);
            }
            self.focus_next(1);
        }
    }

    fn close(&mut self) {
        if !self.sit.open {
            return;
        }
        self.sit.open = false;
        self.alone = false;
        self.no_timer(LEAVE);
        self.no_timer(CLOCK);
        self.no_timer(ALONE);
        self.lower(true);
        if self.keyboard.take().is_some() {
            let front = unsafe { GetForegroundWindow() };
            if front == self.touch && !self.before.is_invalid() {
                let _ = unsafe { SetForegroundWindow(self.before) };
            }
        }
        self.look();
    }

    fn page(&self, body: Body) -> panel::Panel {
        let demo = self.options.demo.is_some();
        panel::panel(&self.snapshot, self.connected, &|s| demo || self.windows.contains_key(&s.id), &self.clock, self.scale(), body)
    }

    fn open_panel(&mut self, closed: notch_core::raster::Bitmap, gently: bool) {
        self.no_timer(SHUT);
        let frame = Frame { edge: self.set.edge, scale: self.scale(), closed: if self.shown == Shown::Thin { self.thin_place() } else { self.icons_place() }, open: self.panel_place(), gently, glass: None };
        match Open::new(&self.composer, frame, &|b| self.page(b), &closed, !(self.still || self.saver)) {
            Ok(p) => {
                let ms = p.play(true, motion::OPEN, Area::default()).unwrap_or(0);
                self.panel = Some(p);
                self.timer(SETTLED, ms.max(50));
                self.tell_screen_readers();
                self.next_minute();
            }
            Err(e) => {
                crate::log(&format!("couldn't open the panel: {e}"));
                self.sit.open = false;
            }
        }
    }

    /// "Resets in 1 h 13 min" is right for a minute. While somebody can see it, it's kept so.
    fn next_minute(&self) {
        self.timer(CLOCK, (60_000 - self.clock.now().rem_euclid(60_000) + 30) as u32);
    }

    fn redraw_panel(&mut self) {
        if self.panel.is_none() || !self.sit.open {
            return;
        }
        let moving = !(self.still || self.saver);
        if let Some(mut p) = self.panel.take() {
            let _ = p.update(&|b| self.page(b), moving);
            self.panel = Some(p);
        }
        self.tell_screen_readers();
    }

    fn tell_screen_readers(&self) {
        if let Some(p) = &self.panel {
            let a = p.area();
            access::set(access::Shown { elements: p.elements.clone(), x: a.x, y: a.y, scale: p.scale(), focus: self.keyboard.flatten() });
        }
    }

    fn point_at(&mut self, x: i32, y: i32) {
        let at = self.panel.as_ref().and_then(|p| p.element_at(x, y));
        if at != self.under_pointer {
            self.under_pointer = at;
            self.mark();
        }
    }

    /// The light on what the pointer is on, or the frame around what the keyboard is on.
    fn mark(&mut self) {
        let focus = self.keyboard.flatten();
        let Some(p) = &mut self.panel else { return };
        let which = self.under_pointer.map(|i| (i, false)).or(focus.map(|i| (i, true)));
        let e = which.and_then(|(i, f)| Some((p.elements.get(i)?.clone(), f)));
        let _ = p.mark(e.as_ref().map(|(e, f)| (e, *f)));
        unsafe {
            let hand = LoadCursorW(None, if self.under_pointer.is_some() { IDC_HAND } else { IDC_ARROW });
            SetCursor(hand.ok());
        }
    }

    fn focus_next(&mut self, step: i32) {
        let Some(p) = &self.panel else { return };
        let usable: Vec<usize> = p.elements.iter().enumerate().filter(|(_, e)| e.action.is_some()).map(|(i, _)| i).collect();
        if usable.is_empty() {
            return;
        }
        let n = usable.len() as i32;
        let now = self.keyboard.flatten().and_then(|f| usable.iter().position(|u| *u == f));
        let next = match now {
            Some(i) => (i as i32 + step).rem_euclid(n),
            None => if step > 0 { 0 } else { n - 1 },
        };
        let i = usable[next as usize];
        self.keyboard = Some(Some(i));
        self.under_pointer = None;
        self.mark();
        access::focused(self.touch, i);
    }

    fn key(&mut self, key: u32, shift: bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        match VIRTUAL_KEY(key as u16) {
            VK_ESCAPE => self.close(),
            VK_TAB => self.focus_next(if shift { -1 } else { 1 }),
            VK_RIGHT | VK_DOWN => self.focus_next(1),
            VK_LEFT | VK_UP => self.focus_next(-1),
            VK_RETURN | VK_SPACE => {
                if let Some(i) = self.keyboard.flatten() {
                    self.use_element(i);
                }
            }
            _ => {}
        }
    }

    fn use_element(&mut self, i: usize) {
        let Some(action) = self.panel.as_ref().and_then(|p| p.elements.get(i)?.action.clone()) else { return };
        match action {
            Action::Show(id) => {
                if let Some(h) = self.windows.get(&id) {
                    sessions::show(*h);
                    self.before = HWND::default();
                    self.close();
                }
            }
            Action::Use(id) => self.pin(&id),
            Action::Automatic(true) => self.ask("DELETE", "/api/pin", String::new()),
            Action::Automatic(false) => {
                if let Some(id) = self.snapshot.line.clone() {
                    self.pin(&id);
                }
            }
            Action::Check => self.ask("POST", "/api/checks", "{}".into()),
            Action::OpenApp => {
                self.open_app();
                self.before = HWND::default();
                self.close();
            }
            Action::Start => {
                if let Err(e) = gate::start() {
                    crate::log(&format!("couldn't start the gateway: {e}"));
                }
            }
        }
    }

    fn pin(&self, line: &str) {
        if let Some((kind, id)) = line.split_once(':') {
            self.ask("PUT", "/api/pin", format!("{{\"type\":{},\"id\":{}}}", quote(kind), quote(id)));
        }
    }

    /// Opens the app's window, which lies beside this program. Without it, the page opens in the
    /// browser, with a link that works once: the token itself never leaves this program.
    fn open_app(&self) {
        if self.options.demo.is_some() {
            return;
        }
        if let Some(app) = gate::app() {
            match gate::open_app(app) {
                Ok(id) => {
                    // The click was here, so only we may let the window come to the front.
                    let _ = unsafe { AllowSetForegroundWindow(id) };
                    return;
                }
                Err(e) => crate::log(&format!("couldn't open the app: {e}")),
            }
        }
        let _ = std::thread::Builder::new().stack_size(192 * 1024).spawn(|| {
            let link = gate::address().and_then(|a| a.request("POST", "/api/app-link", "{}").ok()).filter(|(status, _)| *status == 200);
            if let Some(url) = link.and_then(|(_, body)| Json::parse(&body)?.get("url").text().map(str::to_string)) {
                system::open(&url);
            }
        });
    }

    fn menu(&mut self, x: i32, y: i32) {
        let items: [(&str, bool, String); 10] = [
            ("Icon and ring", !self.set.thin, r#""size":"icons""#.into()),
            ("Thin line", self.set.thin, r#""size":"thin""#.into()),
            ("Show numbers", self.set.numbers, format!("\"numbers\":{}", !self.set.numbers)),
            ("", false, String::new()),
            ("Top edge", self.set.edge == Edge::Top, r#""edge":"top","at":0.5"#.into()),
            ("Left edge", self.set.edge == Edge::Left, r#""edge":"left","at":0.5"#.into()),
            ("Right edge", self.set.edge == Edge::Right, r#""edge":"right","at":0.5"#.into()),
            ("Bottom edge", self.set.edge == Edge::Bottom, r#""edge":"bottom","at":0.5"#.into()),
            ("", false, String::new()),
            ("Hide for an hour", false, format!("\"hiddenUntil\":{}", self.clock.now() + 3_600_000)),
        ];
        if let Some(body) = self.pick(x, y, &items) {
            self.save(&format!("{{\"notch\":{{{body}}}}}"));
        }
    }

    fn bar_menu(&mut self, x: i32, y: i32) {
        let w = &self.widget;
        let items: [(&str, bool, String); 9] = [
            ("Icon and ring", w.look == WidgetLook::Duo, r#""look":"duo""#.into()),
            ("All accounts", w.look == WidgetLook::All, r#""look":"all""#.into()),
            ("One ring", w.look == WidgetLook::One, r#""look":"one""#.into()),
            ("Show numbers", w.numbers, format!("\"numbers\":{}", !w.numbers)),
            ("", false, String::new()),
            ("Left side", w.left, r#""side":"left""#.into()),
            ("Right side", !w.left, r#""side":"right""#.into()),
            ("", false, String::new()),
            ("Turn the widget off", false, r#""on":false"#.into()),
        ];
        // The tray icon has one look and one place.
        let items = if self.bar.place.is_some() { &items[..] } else { &items[8..] };
        if let Some(body) = self.pick(x, y, items) {
            self.save(&format!("{{\"widget\":{{{body}}}}}"));
        }
    }

    /// Windows' own menu, "Open app" first. Returns what was picked.
    fn pick(&mut self, x: i32, y: i32, items: &[(&str, bool, String)]) -> Option<String> {
        let picked = unsafe {
            let menu = CreatePopupMenu().ok()?;
            for (i, (text, on, _)) in items.iter().enumerate() {
                let t = system::wide(text);
                let kind = if text.is_empty() { MF_SEPARATOR } else if *on { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, kind, i + 1, PCWSTR(t.as_ptr()));
            }
            let open = system::wide("Open app");
            let _ = InsertMenuW(menu, 0, MF_BYPOSITION | MF_STRING, 100, PCWSTR(open.as_ptr()));
            let _ = InsertMenuW(menu, 1, MF_BYPOSITION | MF_SEPARATOR, 0, None);
            // A menu closes by itself only when its window is in front. It goes back afterwards.
            let before = GetForegroundWindow();
            let _ = SetForegroundWindow(self.touch);
            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, self.touch, None).0;
            let _ = DestroyMenu(menu);
            if GetForegroundWindow() == self.touch {
                let _ = SetForegroundWindow(before);
            }
            picked
        };
        match picked {
            0 => None,
            100 => {
                self.open_app();
                None
            }
            n => items.get(n as usize - 1).map(|i| i.2.clone()),
        }
    }

    // -------------------------------------------------------------- everything that happens

    /// Returns false when it's time to go.
    fn handle(&mut self, e: Event) -> bool {
        match e {
            Event::News(Some(text)) => {
                if let Some(s) = Snapshot::parse(&text) {
                    self.connected = true;
                    self.take(s);
                    // Both switched off: nothing is left to show, so nothing is left running. The
                    // gateway starts it again when one of them is switched on. Unless this program
                    // holds the addresses of a gateway that may sleep.
                    if !(self.set.on || self.widget.on) && !gate::door::active() {
                        return false;
                    }
                }
            }
            Event::News(None) => {
                self.connected = false;
                self.redraw_panel();
                self.update(true);
            }
            Event::Under(only_moved) => {
                // A window that's dragged about says so 60 times a second. It matters only when
                // it starts or stops touching the notch.
                let front = under::front_touches(self.icons_place(), self.screen.all);
                if !only_moved || front != self.front {
                    self.front = front;
                    self.look();
                    if !only_moved {
                        self.watch_permission();
                    }
                }
                // Somebody turned to something else.
                if self.above && self.sit.open && !self.alone && self.keyboard.is_none() && unsafe { GetForegroundWindow() } != self.front_then {
                    self.close();
                }
            }
            Event::BarMoved => {
                if self.bar.moved() {
                    // One that slides away takes the widget with it at once. Where everything
                    // is, is asked when it has come to rest.
                    self.show_bar();
                    self.timer(BAR, 300);
                }
            }
            Event::Timer(BAR) => self.bar.ask(self.touch),
            Event::BarTaken(taken) => {
                self.bar.answer(taken);
                self.show_bar();
            }
            Event::BarAnew => {
                self.bar.started_anew();
                self.show_bar();
            }
            Event::BarPoint(on) => {
                self.bar.pointed(on);
                if self.above && self.sit.open && self.keyboard.is_none() && !self.alone {
                    if on {
                        self.no_timer(LEAVE);
                    } else {
                        // Time enough to get to the panel.
                        self.timer(LEAVE, 900);
                    }
                }
            }
            Event::BarClick => self.bar_clicked(false),
            Event::BarMenu(x, y) => self.bar_menu(x, y),
            Event::TrayClick(bar::Click::Open { keyboard }) => self.bar_clicked(keyboard),
            Event::TrayClick(bar::Click::Menu(p)) => self.bar_menu(p.x, p.y),
            Event::Timer(ALONE) => {
                if self.alone {
                    self.close();
                }
            }
            Event::Move(x, y) => self.moved(x, y),
            Event::Left => {
                self.tracking = false;
                self.rest = None;
                self.no_timer(REST);
                if self.sit.open && self.keyboard.is_none() {
                    self.under_pointer = None;
                    self.mark();
                    self.timer(LEAVE, 260);
                }
            }
            Event::Press(x, y) => self.pressed(x, y),
            Event::Release(x, y) => self.released(x, y),
            Event::PressRight => {
                if place::lets_clicks_through(&self.sit, &self.set, self.shown) {
                    self.pass_on(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP);
                }
            }
            Event::Menu(x, y) => {
                if !self.sit.open && !self.through {
                    self.menu(x, y);
                }
            }
            Event::Key(key, shift) => self.key(key, shift),
            Event::Shortcut => {
                if self.sit.open {
                    self.close();
                } else {
                    // Where it's looked for: at the notch, or above the widget when there's only that.
                    self.open_from(true, self.widget.on && !self.notch_speaks());
                }
            }
            Event::Unfocused => {
                if self.keyboard.is_some() {
                    self.before = HWND::default();
                    self.close();
                }
            }
            Event::Use(i) => self.use_element(i),
            Event::LostCapture => {
                if self.press.take().is_some() && self.sit.dragging {
                    self.sit.dragging = false;
                    self.set = self.snapshot.notch.clone();
                    self.face.follow_no_more();
                    self.look();
                }
            }
            Event::Timer(REST) => {
                if self.rest.take().is_some() {
                    self.open(false);
                }
            }
            Event::Timer(DROP) => {
                self.sit.dropped = false;
                self.look();
            }
            Event::Timer(CHANGE) => {
                // Usage has reset, or the hour is over: the gateway knows the new numbers.
                self.wait_for_changes();
                self.look();
                self.ask("POST", "/api/network", "{}".into());
            }
            Event::Timer(SETTLED) => {
                if self.sit.open {
                    // The panel covers the closed notch now, whose light and movement can rest.
                    if !self.above {
                        self.face.hide();
                    }
                    if let Some(p) = &self.panel {
                        p.rest();
                    }
                }
                self.face.tidy();
            }
            Event::Timer(SHUT) => {
                if !self.sit.open {
                    self.panel = None;
                    self.windows = HashMap::new();
                    access::set(access::Shown::default());
                    system::give_back_memory();
                }
            }
            Event::Timer(LEAVE) => self.close(),
            Event::Timer(CLOCK) => {
                self.redraw_panel();
                if self.sit.open {
                    self.next_minute();
                }
            }
            Event::Timer(SEEN) => {
                if let Some(id) = self.looking_at.take() {
                    self.ask("POST", "/api/answered", format!("{{\"session\":{}}}", quote(&id)));
                }
            }
            Event::Timer(NEXT) => {
                self.demo_step += 1;
                self.demo();
            }
            Event::Timer(QUIET) => {
                let mut p = POINT::default();
                let _ = unsafe { GetCursorPos(&mut p) };
                if self.place.holds(p.x as f32, p.y as f32, 1.0) {
                    self.timer(QUIET, 1200);
                } else {
                    self.through = false;
                    self.touchable();
                }
            }
            Event::Screen => {
                self.screen = system::screen();
                self.look();
            }
            Event::Wishes => {
                let (screen, still, light) = (system::screen(), system::wants_still(), system::light_taskbar());
                self.clear = system::shows_through();
                if screen != self.screen || still != self.still || light != self.light {
                    (self.screen, self.still, self.light) = (screen, still, light);
                    self.look();
                }
            }
            Event::Locked(on) => {
                self.locked = on;
                self.look();
            }
            Event::Display(on) => {
                self.display_off = !on;
                self.look();
            }
            Event::Saver(on) => {
                self.saver = on;
                self.update(true);
            }
            Event::Quit => return false,
            Event::Timer(_) => {}
        }
        true
    }
}

/// A name for this person's copy: each claude-nonstop folder may have one notch.
fn copy_name() -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in gate::home().to_string_lossy().to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("claude-nonstop-notch-{h:016x}")
}

pub fn run(options: Options) -> i32 {
    match unsafe { start(options) } {
        Ok(()) => 0,
        Err(e) => {
            crate::log(&format!("couldn't start: {e}"));
            1
        }
    }
}

unsafe fn start(options: Options) -> Result<()> {
    unsafe {
        let name = system::wide(copy_name());
        let title = PCWSTR(name.as_ptr());
        if options.quit || options.replace {
            if let Ok(running) = FindWindowW(TOUCH, title) {
                let _ = PostMessageW(Some(running), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            if options.quit {
                return Ok(());
            }
        }
        // One copy only: a second start does nothing. It waits a moment first, because the other
        // one may be on its way out: switched off and on again, or being replaced.
        let one = CreateMutexW(None, false, title)?;
        if options.demo.is_none() && WaitForSingleObject(one, if options.replace { 10_000 } else { 2_000 }) == WAIT_TIMEOUT {
            return Ok(());
        }
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(picture_proc), hInstance: inst, lpszClassName: PICTURES, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(touch_proc), hInstance: inst, lpszClassName: TOUCH, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        notch_core::text::use_system_fonts(system::find_font);
        let touch = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, TOUCH, title, WS_POPUP, 0, 0, 1, 1, None, None, Some(inst), None)?;
        HAND.set(touch);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(bar_proc), hInstance: inst, lpszClassName: bar::TOUCH, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        let over_bar = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, bar::TOUCH, None, WS_POPUP, 0, 0, 1, 1, None, None, Some(inst), None)?;
        ANEW.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let _ = WTSRegisterSessionNotification(touch, NOTIFY_FOR_THIS_SESSION);
        for what in [&GUID_CONSOLE_DISPLAY_STATE, &GUID_POWER_SAVING_STATUS] {
            let _ = RegisterPowerSettingNotification(HANDLE(touch.0), what, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        let live = options.demo.is_none();
        if live {
            // If it ever crashes, Windows starts it again.
            let _ = RegisterApplicationRestart(None, RESTART_NO_REBOOT | RESTART_NO_PATCH);
        }
        let mut app = App::new(inst, touch, over_bar, options)?;
        if live {
            let to = touch.0 as usize;
            let _ = std::thread::Builder::new().stack_size(192 * 1024).spawn(move || {
                let send = |m: u32, l: isize| {
                    let _ = PostMessageW(Some(HWND(to as *mut _)), m, WPARAM(0), LPARAM(l));
                };
                gate::listen(
                    |news| match news {
                        News::Snapshot(text) => send(NEWS, Box::into_raw(Box::new(text)) as isize),
                        News::Gone => send(GONE, 0),
                    },
                    |seen| system::wait_for(&gate::file(), seen),
                    Some(gate::door::Tools { key: vault::key, log: crate::log }),
                );
            });
        }
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_WIN};
            // Another program may have it already. Then there's the pointer.
            let _ = RegisterHotKey(Some(touch), SHORTCUT, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 'C' as u32);
        }
        app.look();
        if app.options.open {
            app.open(false);
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DISPATCHING.set(true);
            DispatchMessageW(&m);
            loop {
                let all = EVENTS.with_borrow_mut(std::mem::take);
                if all.is_empty() {
                    break;
                }
                for e in all {
                    if !app.handle(e) {
                        return Ok(());
                    }
                }
            }
            DISPATCHING.set(false);
        }
        Ok(())
    }
}
