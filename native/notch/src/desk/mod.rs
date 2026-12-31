//! The notch on macOS and Linux: when it opens, shrinks, hides and what each click does. The
//! system's part is behind `Desk`, so all of this is tested without a screen. Windows has its own
//! version of it (win/mod.rs), which grew together with the ways Windows lets things move.

pub mod pictures;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod scene;

use notch_core::draw;
use notch_core::json::{quote, Json};
use notch_core::model::{example, Clock, Edge, Look as WidgetLook, NotchSettings, Snapshot, State, WidgetSettings};
use notch_core::panel::{self, Action, Body, Element, Panel};
use notch_core::place::{self, Area, Shown, Situation};
use notch_core::raster::Bitmap;
use notch_core::widget::{self, View};
use std::collections::HashMap;

use crate::options::Options;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Screen {
    /// The whole screen, and the part the system's own bars leave free.
    pub all: Area,
    pub free: Area,
    pub scale: f32,
    /// The camera at the top of some MacBooks.
    pub camera: Option<Area>,
}

/// One-shot timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timer {
    /// The pointer has rested on it.
    Rest,
    /// Seen for long enough over an app.
    Drop,
    /// Something on it changes by itself now.
    Change,
    Leave,
    /// The panel has finished closing.
    Shut,
    /// "Resets in 1 h 13 min" is a minute old.
    Clock,
    Seen,
    /// It opened by itself and nobody touched it.
    Alone,
    Next,
    /// The next picture of something that moves (Linux, where nobody else moves things for us).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Step,
}

/// Everything the closed notch shows. While this stays the same, nothing is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub shown: Shown,
    pub state: State,
    pub edge: Edge,
    pub left: (i32, i32),
    pub number: Option<String>,
    pub moving: bool,
    pub scale: f32,
    pub icons: Area,
    pub thin: Area,
}

/// The panel as it opens.
pub struct Opening<'a> {
    pub edge: Edge,
    pub scale: f32,
    /// The closed notch it grows out of. None: it belongs to the widget, and simply appears.
    pub closed: Option<(Area, Bitmap)>,
    pub open: Area,
    pub page: &'a Panel,
    pub moving: bool,
    pub gently: bool,
}

/// The widget in the menu bar or among the tray icons.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub view: View,
    pub words: String,
    pub moving: bool,
}

/// What a system has to be able to do.
pub trait Desk {
    /// Something that names a window.
    type Window: Copy + PartialEq + std::fmt::Debug;
    fn screen(&self) -> Screen;
    fn timer(&mut self, t: Timer, ms: u32);
    fn no_timer(&mut self, t: Timer);
    fn closed(&mut self, look: &Look, gently: bool);
    fn open(&mut self, o: Opening);
    fn page(&mut self, page: &Panel, moving: bool);
    /// The light on an element, or the frame around the one the keyboard is on.
    fn mark(&mut self, mark: Option<(Bitmap, f32, f32)>);
    /// Closes the panel into `to`, and says how long that takes in milliseconds.
    fn shut(&mut self, to: Option<Area>, gently: bool) -> u32;
    fn gone(&mut self);
    /// Where the pointer is felt. Everywhere else it goes to what lies beneath.
    fn touch(&mut self, at: Option<Area>, panel: bool);
    /// Follows the pointer while it's dragged.
    fn follow(&mut self, at: Area);
    fn widget(&mut self, w: Option<&Wish>);
    /// Where the widget is, for the panel that belongs to it.
    fn widget_at(&self) -> Option<Area>;
    /// Whether another window lies under this place, and whether one fills the screen.
    fn under(&mut self, at: Area) -> (bool, bool);
    fn front(&self) -> Option<Self::Window>;
    /// The window a session's process belongs to.
    fn find(&self, pid: u32) -> Option<Self::Window>;
    fn raise(&mut self, w: Self::Window);
    /// Takes the keyboard for the panel, or gives it back.
    fn keyboard(&mut self, take: bool);
    /// Shows a menu. The answer comes as `Event::Picked`.
    fn menu(&mut self, x: f32, y: f32, items: Vec<(String, bool)>);
}

pub enum Event {
    News(Option<String>),
    Under,
    Move(f32, f32),
    Left,
    Press(f32, f32),
    Release(f32, f32),
    Menu(f32, f32),
    Picked(Option<usize>),
    Key(Key),
    Shortcut,
    Unfocused,
    Widget { keyboard: bool },
    WidgetMenu(f32, f32),
    /// A screen reader used an element.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Use(usize),
    Timer(Timer),
    Screen,
    /// Reduced motion or battery saver was switched.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Still(bool),
    Locked(bool),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Next,
    Back,
    Use,
    Close,
}

pub struct App<D: Desk, C: Clock> {
    pub desk: D,
    clock: C,
    options: Options,
    snapshot: Snapshot,
    connected: bool,
    set: NotchSettings,
    widget: WidgetSettings,
    sit: Situation,
    screen: Screen,
    shown: Shown,
    look: Option<Look>,
    wish: Option<Wish>,
    still: bool,
    locked: bool,
    rest: Option<(f32, f32)>,
    press: Option<(f32, f32)>,
    elements: Vec<Element>,
    panel_at: Area,
    has_panel: bool,
    keyboard: Option<Option<usize>>,
    pointer_on: Option<usize>,
    windows: HashMap<String, D::Window>,
    looking_at: Option<String>,
    above: bool,
    alone: bool,
    menu: Vec<(&'static str, String)>,
    step: usize,
    /// Sends a small request on a thread of its own. Tests listen here instead.
    pub ask: fn(&'static str, &'static str, String),
    pub open_app: fn(),
}

const DEMO: [(State, u32); 8] = [(State::Thinking, 5), (State::Working, 5), (State::Needs, 9), (State::Working, 4), (State::Idle, 5), (State::Thinking, 3), (State::Limit, 9), (State::Offline, 5)];

/// The camera's own black stays free: the notch moves beside it, to the nearer side.
fn beside_camera(mut a: Area, camera: Option<Area>, scale: f32) -> Area {
    if let Some(c) = camera.filter(|c| c.touches(&a)) {
        let gap = 8.0 * scale;
        a.x = if a.x + a.w / 2.0 < c.x + c.w / 2.0 { c.x - gap - a.w } else { c.x + c.w + gap };
    }
    a
}

impl<D: Desk, C: Clock> App<D, C> {
    pub fn new(desk: D, clock: C, options: Options, still: bool) -> App<D, C> {
        let screen = desk.screen();
        App {
            desk,
            clock,
            options,
            snapshot: Snapshot::default(),
            connected: false,
            set: NotchSettings::default(),
            widget: WidgetSettings::default(),
            sit: Situation::default(),
            screen,
            shown: Shown::Nothing,
            look: None,
            wish: None,
            still,
            locked: false,
            rest: None,
            press: None,
            elements: Vec::new(),
            panel_at: Area::default(),
            has_panel: false,
            keyboard: None,
            pointer_on: None,
            windows: HashMap::new(),
            looking_at: None,
            above: false,
            alone: false,
            menu: Vec::new(),
            step: 0,
            ask: |method, path, body| {
                let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
                    if let Some(a) = gate::address() {
                        let _ = a.request(method, path, &body);
                    }
                });
            },
            open_app: || (),
        }
    }

    pub fn start(&mut self) {
        if self.options.demo.is_some() {
            self.demo();
        }
        self.look();
        if self.options.open {
            self.open(false, false);
        }
    }

    fn demo(&mut self) {
        let fixed = self.options.demo.flatten();
        let (state, seconds) = fixed.map_or(DEMO[self.step % DEMO.len()], |s| (s, 0));
        let mut s = example(state, self.clock.now());
        s.notch.edge = self.options.edge.unwrap_or(if self.step == 0 { Edge::Top } else { self.set.edge });
        s.notch.at = self.set.at;
        s.notch.thin = self.options.thin;
        s.notch.numbers = self.options.numbers;
        s.notch.over = self.options.over.unwrap_or_default();
        s.notch.on = !self.options.no_notch;
        s.widget = WidgetSettings { on: self.options.widget.is_some() || self.options.tray, look: self.options.widget.unwrap_or_default(), numbers: self.options.numbers, ..Default::default() };
        self.connected = true;
        self.take(s);
        if fixed.is_none() {
            self.desk.timer(Timer::Next, seconds * 1000);
        }
    }

    fn send(&self, method: &'static str, path: &'static str, body: String) {
        if self.options.demo.is_none() && !(path == "/api/network" && gate::door::asleep()) {
            (self.ask)(method, path, body);
        }
    }

    // ------------------------------------------------------------ what's new

    fn take(&mut self, s: Snapshot) {
        let new = s.state != self.snapshot.state;
        let (loud, calm) = (new && s.state.loud(), new && !s.state.loud());
        let needs = new && s.state == State::Needs;
        if !self.sit.dragging {
            self.set = s.notch.clone();
        }
        self.widget = s.widget.clone();
        self.snapshot = s;
        if loud {
            self.sit.dropped = true;
            self.desk.timer(Timer::Drop, 5000);
        } else if calm {
            self.sit.dropped = false;
            self.desk.no_timer(Timer::Drop);
        }
        self.wait_for_changes();
        self.redraw_panel();
        self.look();
        self.watch_permission();
        if needs && self.widget.on && self.widget.pop_up && !self.notch_speaks() {
            self.open(false, true);
            if self.sit.open {
                self.alone = true;
                self.desk.timer(Timer::Alone, 10_000);
            }
        } else if calm && self.alone {
            self.close();
        }
    }

    fn notch_speaks(&self) -> bool {
        self.set.on && self.set.hidden_until.is_none_or(|t| t <= self.clock.now())
    }

    /// A permission prompt whose terminal has been in front for five seconds was answered, or
    /// somebody is on it.
    fn watch_permission(&mut self) {
        let front = self.desk.front();
        let id = self.snapshot.sessions.iter().find(|s| s.state == State::Needs && s.pid.is_some()).filter(|s| front.is_some() && s.pid.and_then(|p| self.desk.find(p)) == front).map(|s| s.id.clone());
        if id != self.looking_at {
            match id {
                Some(_) => self.desk.timer(Timer::Seen, 5000),
                None => self.desk.no_timer(Timer::Seen),
            }
            self.looking_at = id;
        }
    }

    fn wait_for_changes(&mut self) {
        let now = self.clock.now();
        match [self.snapshot.next_change(now), self.set.hidden_until.filter(|t| *t > now)].into_iter().flatten().min() {
            Some(t) => self.desk.timer(Timer::Change, (t - now + 500).clamp(1000, 24 * 86_400_000) as u32),
            None => self.desk.no_timer(Timer::Change),
        }
    }

    // ------------------------------------------------------------ what's shown

    fn scale(&self) -> f32 {
        self.options.scale.unwrap_or(self.screen.scale)
    }
    fn icons_place(&self) -> Area {
        let size = place::closed_px(&self.set, false, self.scale());
        beside_camera(place::spot(self.screen.free, self.set.edge, self.set.at, size, size), self.screen.camera, self.scale())
    }
    fn thin_place(&self) -> Area {
        beside_camera(place::spot(self.screen.free, self.set.edge, self.set.at, place::closed_px(&self.set, false, self.scale()), place::closed_px(&self.set, true, self.scale())), self.screen.camera, self.scale())
    }
    fn panel_place(&self) -> Area {
        let k = self.scale();
        let (w, h) = ((panel::W * k).round(), (panel::H * k).round());
        if !self.above {
            return place::spot(self.screen.free, self.set.edge, self.set.at, place::closed_px(&self.set, false, k), (w, h));
        }
        // By the widget: below a bar at the top, above one at the bottom.
        let (all, free) = (self.screen.all, self.screen.free);
        let a = self.desk.widget_at().unwrap_or(Area::new(free.x + free.w, if cfg!(target_os = "macos") { all.y } else { free.y + free.h }, 0.0, 0.0));
        let x = (a.x + a.w / 2.0 - w / 2.0).min(free.x + free.w - 16.0 * k - w).max(free.x + 16.0 * k);
        let y = if a.y + a.h / 2.0 > all.y + all.h / 2.0 { a.y.min(free.y + free.h) - 10.0 * k - h } else { (a.y + a.h).max(free.y) + 10.0 * k };
        Area::new(x.round(), y.round(), w, h)
    }

    fn look(&mut self) {
        if (self.set.on || self.widget.on) && !self.locked {
            let at = self.icons_place();
            (self.sit.covered, self.sit.full_screen) = self.desk.under(at);
            self.sit.covered &= self.set.on;
        }
        self.update(true);
    }

    fn update(&mut self, gently: bool) {
        self.sit.away = self.locked;
        let gently = gently && !self.still;
        if self.sit.open && (self.sit.away || self.sit.full_screen) {
            self.sit.open = false;
        }
        let shown = place::shown(&Situation { open: self.sit.open && !self.above, ..self.sit }, &self.set, self.clock.now());
        let state = if self.connected { self.snapshot.state } else { State::Offline };
        let left = self.snapshot.left();
        let look = Look {
            shown,
            state,
            edge: self.set.edge,
            left: (left.0.round() as i32, left.1.round() as i32),
            number: self.set.numbers.then(|| self.snapshot.number(&self.clock)),
            moving: place::moving(shown, self.still),
            scale: self.scale(),
            icons: self.icons_place(),
            thin: self.thin_place(),
        };
        let closing = !self.sit.open && self.has_panel;
        if self.sit.open && !self.has_panel {
            let page = self.draw_page();
            self.panel_at = self.panel_place();
            let closed = (!self.above).then(|| (if self.shown == Shown::Thin { look.thin } else { look.icons }, draw::closed(state, look.edge, (left.0, left.1), look.number.as_deref(), look.scale)));
            self.desk.open(Opening { edge: if self.above { Edge::Bottom } else { look.edge }, scale: look.scale, closed, open: self.panel_at, page: &page, moving: !self.still, gently });
            self.elements = page.elements;
            self.has_panel = true;
            self.next_minute();
        } else if closing {
            let to = (!self.above).then_some(if shown == Shown::Thin { look.thin } else { look.icons });
            let ms = self.desk.shut(to, gently);
            self.has_panel = false;
            self.elements.clear();
            self.desk.timer(Timer::Shut, ms.max(10));
        }
        if self.look.as_ref() != Some(&look) {
            self.desk.closed(&look, gently && !closing);
            self.look = Some(look);
        }
        self.shown = shown;
        self.show_widget();
        self.touchable();
    }

    fn touchable(&mut self) {
        let k = self.scale();
        if self.has_panel {
            // Leaving it by a hair doesn't close it.
            let (a, m) = (self.panel_at, (6.0 * k).round());
            return self.desk.touch(Some(Area::new(a.x - m, a.y - m, a.w + 2.0 * m, a.h + 2.0 * m)), true);
        }
        let at = match self.shown {
            Shown::Nothing | Shown::Open => None,
            // Nothing can be passed on here once it has landed on us, so over an app nothing does.
            // The panel opens with the shortcut or the widget then.
            Shown::Thin if place::lets_clicks_through(&self.sit, &self.set, Shown::Thin) => None,
            Shown::Thin => Some(self.thin_place()),
            Shown::Icons => Some(self.icons_place()),
        };
        self.desk.touch(at, false);
    }

    fn show_widget(&mut self) {
        let wish = self.widget.on.then(|| Wish {
            view: View::of(&self.snapshot, self.connected, &self.widget, false, &self.clock),
            words: widget::words(&self.snapshot, self.connected, &self.clock),
            moving: !self.still && !self.sit.away,
        });
        if wish != self.wish {
            self.desk.widget(wish.as_ref());
            self.wish = wish;
        }
    }

    // ------------------------------------------------------------ the panel

    fn draw_page(&self) -> Panel {
        let demo = self.options.demo.is_some();
        panel::panel(&self.snapshot, self.connected, &|s| demo || self.windows.contains_key(&s.id), &self.clock, self.scale(), if self.above { Body::Solid } else { Body::Black })
    }

    fn redraw_panel(&mut self) {
        if self.has_panel && self.sit.open {
            let page = self.draw_page();
            self.desk.page(&page, !self.still);
            self.elements = page.elements;
        }
    }

    fn next_minute(&mut self) {
        let ms = 60_000 - self.clock.now().rem_euclid(60_000) + 30;
        self.desk.timer(Timer::Clock, ms as u32);
    }

    fn open(&mut self, by_keyboard: bool, above: bool) {
        self.rest = None;
        self.desk.no_timer(Timer::Rest);
        if self.sit.open || self.sit.full_screen || self.sit.away {
            return;
        }
        self.windows = self.snapshot.sessions.iter().filter_map(|s| Some((s.id.clone(), self.desk.find(s.pid?)?))).collect();
        self.desk.no_timer(Timer::Shut);
        self.above = above;
        self.alone = false;
        self.sit.open = true;
        if self.connected && self.snapshot.checked.is_none_or(|t| self.clock.now() - t > 5 * 60_000) {
            self.send("POST", "/api/look", "{}".into());
        }
        self.keyboard = by_keyboard.then_some(None);
        self.pointer_on = None;
        self.update(true);
        if by_keyboard {
            self.desk.keyboard(true);
            self.focus(1);
        }
    }

    fn close(&mut self) {
        if !self.sit.open {
            return;
        }
        self.sit.open = false;
        self.alone = false;
        for t in [Timer::Leave, Timer::Clock, Timer::Alone] {
            self.desk.no_timer(t);
        }
        if self.keyboard.take().is_some() {
            self.desk.keyboard(false);
        }
        self.look();
    }

    fn element_at(&self, x: f32, y: f32) -> Option<usize> {
        let k = self.scale();
        let (ux, uy) = ((x - self.panel_at.x) / k, (y - self.panel_at.y) / k);
        self.elements.iter().position(|e| e.action.is_some() && Area::new(e.x, e.y, e.w, e.h).holds(ux, uy, 0.0))
    }

    fn mark(&mut self) {
        let which = self.pointer_on.map(|i| (i, false)).or(self.keyboard.flatten().map(|i| (i, true)));
        let k = self.scale();
        let mark = which.and_then(|(i, focus)| self.elements.get(i).map(|e| panel::mark(e, focus, k)));
        self.desk.mark(mark);
    }

    fn focus(&mut self, step: i32) {
        let usable: Vec<usize> = self.elements.iter().enumerate().filter(|(_, e)| e.action.is_some()).map(|(i, _)| i).collect();
        if usable.is_empty() {
            return;
        }
        let n = usable.len() as i32;
        let next = match self.keyboard.flatten().and_then(|f| usable.iter().position(|u| *u == f)) {
            Some(i) => (i as i32 + step).rem_euclid(n),
            None if step > 0 => 0,
            None => n - 1,
        };
        self.keyboard = Some(Some(usable[next as usize]));
        self.pointer_on = None;
        self.mark();
    }

    /// What's on the panel, for a screen reader: each element, and where it is on the screen.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn elements(&self) -> (&[Element], Area, f32) {
        (&self.elements, self.panel_at, self.scale())
    }

    fn use_element(&mut self, i: usize) {
        let Some(action) = self.elements.get(i).and_then(|e| e.action.clone()) else { return };
        match action {
            Action::Show(id) => {
                if let Some(w) = self.windows.get(&id).copied() {
                    self.close();
                    self.desk.raise(w);
                }
            }
            Action::Use(id) => self.pin(&id),
            Action::Automatic(true) => self.send("DELETE", "/api/pin", String::new()),
            Action::Automatic(false) => {
                if let Some(id) = self.snapshot.line.clone() {
                    self.pin(&id);
                }
            }
            Action::Check => self.send("POST", "/api/checks", "{}".into()),
            Action::OpenApp => {
                self.close();
                self.app();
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
            self.send("PUT", "/api/pin", format!("{{\"type\":{},\"id\":{}}}", quote(kind), quote(id)));
        }
    }

    /// The app's window, or the page in the browser where there's none.
    fn app(&self) {
        if self.options.demo.is_none() {
            (self.open_app)();
        }
    }

    // ------------------------------------------------------------ menus

    fn notch_menu(&mut self, x: f32, y: f32) {
        let s = &self.set;
        let edge = |e: Edge| format!("\"edge\":{},\"at\":0.5", quote(e.name()));
        let items = vec![
            ("Icon and ring", !s.thin, r#""size":"icons""#.to_string()),
            ("Thin line", s.thin, r#""size":"thin""#.into()),
            ("Show numbers", s.numbers, format!("\"numbers\":{}", !s.numbers)),
            ("", false, String::new()),
            ("Top edge", s.edge == Edge::Top, edge(Edge::Top)),
            ("Left edge", s.edge == Edge::Left, edge(Edge::Left)),
            ("Right edge", s.edge == Edge::Right, edge(Edge::Right)),
            ("Bottom edge", s.edge == Edge::Bottom, edge(Edge::Bottom)),
            ("", false, String::new()),
            ("Hide for an hour", false, format!("\"hiddenUntil\":{}", self.clock.now() + 3_600_000)),
        ];
        self.pop_up(x, y, "notch", items);
    }

    fn widget_menu(&mut self, x: f32, y: f32) {
        let w = &self.widget;
        let mut items = vec![];
        // A tray icon on Linux has one look.
        if cfg!(target_os = "macos") {
            items.extend([
                ("Icon and ring", w.look == WidgetLook::Duo, r#""look":"duo""#.to_string()),
                ("All accounts", w.look == WidgetLook::All, r#""look":"all""#.into()),
                ("One ring", w.look == WidgetLook::One, r#""look":"one""#.into()),
                ("Show numbers", w.numbers, format!("\"numbers\":{}", !w.numbers)),
                ("", false, String::new()),
            ]);
        }
        items.push(("Turn the widget off", false, r#""on":false"#.into()));
        self.pop_up(x, y, "widget", items);
    }

    fn pop_up(&mut self, x: f32, y: f32, part: &'static str, items: Vec<(&'static str, bool, String)>) {
        let mut shown = vec![("Open app".to_string(), false), (String::new(), false)];
        self.menu = vec![("", String::new()), ("", String::new())];
        for (text, on, change) in items {
            shown.push((text.into(), on));
            self.menu.push((part, change));
        }
        self.desk.menu(x, y, shown);
    }

    fn picked(&mut self, i: Option<usize>) {
        let menu = std::mem::take(&mut self.menu);
        match i {
            Some(0) if !menu.is_empty() => self.app(),
            Some(i) => {
                if let Some((part, change)) = menu.get(i).filter(|(_, c)| !c.is_empty()) {
                    self.save(&format!("{{{}:{{{change}}}}}", quote(part)));
                }
            }
            None => {}
        }
    }

    /// Saved by the gateway, which tells it back. Shown at once all the same.
    fn save(&mut self, body: &str) {
        if self.options.demo.is_some() {
            if let Some(j) = Json::parse(body) {
                let n = j.get("notch");
                match n.get("edge").text() {
                    Some("left") => self.set.edge = Edge::Left,
                    Some("right") => self.set.edge = Edge::Right,
                    Some("bottom") => self.set.edge = Edge::Bottom,
                    Some("top") => self.set.edge = Edge::Top,
                    _ => {}
                }
                if let Some(at) = n.get("at").number() {
                    self.set.at = at as f32;
                }
            }
            self.look();
        }
        self.send("PATCH", "/api/settings", body.to_string());
    }

    // ------------------------------------------------------------ the pointer

    fn moved(&mut self, x: f32, y: f32) {
        let k = self.scale();
        let far = |from: (f32, f32), by: f32| (x - from.0).hypot(y - from.1) >= by * k;
        if let Some(from) = self.press {
            if !self.sit.dragging && !self.sit.open && far(from, 6.0) {
                self.sit.dragging = true;
                self.desk.no_timer(Timer::Rest);
            }
            if self.sit.dragging {
                (self.set.edge, self.set.at) = place::nearest(self.screen.free, x, y);
                self.sit.covered = false;
                self.update(false);
                let p = self.icons_place();
                self.desk.follow(Area::new(x - p.w / 2.0, y - p.h / 2.0, p.w, p.h));
            }
            return;
        }
        if self.sit.open {
            self.desk.no_timer(Timer::Leave);
            self.desk.no_timer(Timer::Alone);
            self.alone = false;
            let at = self.element_at(x, y);
            if at != self.pointer_on {
                self.pointer_on = at;
                self.mark();
            }
            return;
        }
        if !self.set.click_to_open && self.rest.is_none_or(|r| far(r, 5.0)) {
            self.rest = Some((x, y));
            self.desk.timer(Timer::Rest, 320);
        }
    }

    fn released(&mut self, x: f32, y: f32) {
        let Some(from) = self.press.take() else { return };
        if self.sit.open {
            let (a, b) = (self.element_at(from.0, from.1), self.element_at(x, y));
            if let Some(i) = a.filter(|_| a == b) {
                self.use_element(i);
            }
        } else if !self.sit.dragging {
            self.open(false, false);
        } else {
            self.sit.dragging = false;
            (self.set.edge, self.set.at) = place::nearest(self.screen.free, x, y);
            self.look = None;
            self.look();
            self.save(&format!("{{\"notch\":{{\"edge\":{},\"at\":{:.4}}}}}", quote(self.set.edge.name()), self.set.at));
        }
    }

    // ------------------------------------------------------------ everything that happens

    /// Returns false when it's time to go.
    pub fn handle(&mut self, e: Event) -> bool {
        match e {
            Event::News(Some(text)) => {
                if let Some(s) = Snapshot::parse(&text) {
                    self.connected = true;
                    self.take(s);
                    // Nothing is left to show, so nothing is left running, unless this program
                    // holds the addresses of a gateway that may sleep.
                    return self.set.on || self.widget.on || gate::door::active();
                }
            }
            Event::News(None) => {
                self.connected = false;
                self.redraw_panel();
                self.update(true);
            }
            Event::Under => {
                self.look();
                self.watch_permission();
            }
            Event::Move(x, y) => self.moved(x, y),
            Event::Left => {
                self.rest = None;
                self.desk.no_timer(Timer::Rest);
                if self.sit.open && self.keyboard.is_none() {
                    self.pointer_on = None;
                    self.mark();
                    self.desk.timer(Timer::Leave, if self.above { 900 } else { 260 });
                }
            }
            Event::Press(x, y) => {
                self.desk.no_timer(Timer::Rest);
                self.rest = None;
                self.press = Some((x, y));
            }
            Event::Release(x, y) => self.released(x, y),
            Event::Menu(x, y) => {
                if !self.sit.open {
                    self.notch_menu(x, y);
                }
            }
            Event::WidgetMenu(x, y) => self.widget_menu(x, y),
            Event::Picked(i) => self.picked(i),
            Event::Key(key) => match key {
                Key::Close => self.close(),
                Key::Next => self.focus(1),
                Key::Back => self.focus(-1),
                Key::Use => {
                    if let Some(i) = self.keyboard.flatten() {
                        self.use_element(i);
                    }
                }
            },
            Event::Shortcut => {
                if self.sit.open {
                    self.close();
                } else {
                    self.open(true, self.widget.on && !self.notch_speaks());
                }
            }
            Event::Unfocused => {
                if self.keyboard.is_some() {
                    self.close();
                }
            }
            Event::Widget { keyboard } => {
                if self.widget.click_opens_app {
                    self.app();
                } else if self.sit.open {
                    self.close();
                } else {
                    self.open(keyboard, true);
                }
            }
            Event::Use(i) => self.use_element(i),
            Event::Timer(t) => match t {
                Timer::Rest => {
                    if self.rest.take().is_some() {
                        self.open(false, false);
                    }
                }
                Timer::Drop => {
                    self.sit.dropped = false;
                    self.look();
                }
                Timer::Change => {
                    self.wait_for_changes();
                    self.look();
                    self.send("POST", "/api/network", "{}".into());
                }
                Timer::Leave => self.close(),
                Timer::Shut => {
                    if !self.sit.open {
                        self.desk.gone();
                        self.windows = HashMap::new();
                    }
                }
                Timer::Clock => {
                    self.redraw_panel();
                    if self.sit.open {
                        self.next_minute();
                    }
                }
                Timer::Seen => {
                    if let Some(id) = self.looking_at.take() {
                        self.send("POST", "/api/answered", format!("{{\"session\":{}}}", quote(&id)));
                    }
                }
                Timer::Alone => {
                    if self.alone {
                        self.close();
                    }
                }
                Timer::Next => {
                    self.step += 1;
                    self.demo();
                }
                // Dealt with where the pictures are.
                Timer::Step => {}
            },
            Event::Screen => {
                self.screen = self.desk.screen();
                self.look = None;
                self.look();
            }
            Event::Still(still) => {
                self.still = still;
                self.look();
            }
            Event::Locked(on) => {
                self.locked = on;
                self.look();
            }
            Event::Quit => return false,
        }
        true
    }
}

/// Opens the app's window, or the page in the browser with a link that works once.
#[cfg(unix)]
pub fn open_app_or(browse: fn(&str)) {
    if let Some(app) = gate::app() {
        match gate::open_app(app) {
            Ok(_) => return,
            Err(e) => crate::log(&format!("couldn't open the app: {e}")),
        }
    }
    let _ = std::thread::Builder::new().stack_size(192 * 1024).spawn(move || {
        let link = gate::address().and_then(|a| a.request("POST", "/api/app-link", "{}").ok()).filter(|(status, _)| *status == 200);
        if let Some(url) = link.and_then(|(_, body)| Json::parse(&body)?.get("url").text().map(str::to_string)).filter(|u| u.starts_with("http://127.0.0.1:")) {
            browse(&url);
        }
    });
}

#[cfg(test)]
mod tests;
