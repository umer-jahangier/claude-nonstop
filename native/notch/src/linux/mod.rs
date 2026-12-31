//! The notch on Linux: one loop that sleeps in poll() until the desktop, the session bus or the
//! gateway has something to say, or a timer is due. Nobody moves things for a program here, so
//! while an icon moves, the notch shows its next picture eight times a second. They're drawn once.

mod bus;
mod wayland;
mod x11;

use crate::desk::pictures::{strip, Strip};
use crate::desk::scene::{Scene, Sheet, STEP_MS};
use crate::desk::{App, Desk, Event, Look, Opening, Screen, Timer, Wish};
use crate::options::Options;
use crate::unix::{self, WallClock};
use bus::Bus;
use notch_core::draw::{self, HALO};
use notch_core::motion::{Moves, CLOSE, OPEN};
use notch_core::panel::Panel;
use notch_core::place::{Area, Shown};
use notch_core::raster::{Bitmap, Canvas, Color, Path};
use notch_core::text::{self, style, Align};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A window of the other side: X11 or Wayland.
pub type Id = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Notch = 0,
    Panel = 1,
    Menu = 2,
}

/// What X11 and Wayland each do their own way.
pub trait Windows {
    fn fd(&self) -> RawFd;
    /// Reads what has come and sends what's waiting. False: the desktop is gone.
    fn dispatch(&mut self, out: &mut Vec<Event>) -> bool;
    /// Only sends what's waiting.
    fn flush(&mut self);
    fn screen(&self) -> Screen;
    /// Shows this picture there. Only `dirty` (x, y, w, h) differs from the last one.
    fn show(&mut self, which: Which, at: Area, sheet: &Sheet, dirty: Option<(i32, i32, i32, i32)>);
    fn hide(&mut self, which: Which);
    /// Finished pictures of what moves on the closed notch, for the desktop to keep. Afterwards
    /// `step` shows one of them, which costs next to nothing. False: it can't do that.
    fn keep(&mut self, _at: (i32, i32), _pictures: &[Bitmap]) {}
    fn step(&mut self, _which: usize) -> bool {
        false
    }
    /// Where a window feels the pointer, on the screen.
    fn input(&mut self, which: Which, at: Option<Area>);
    fn under(&mut self, at: Area) -> (bool, bool);
    fn front(&self) -> Option<Id>;
    fn find(&self, family: &[u32]) -> Option<Id>;
    fn raise(&mut self, w: Id);
    fn keyboard(&mut self, take: bool);
}

struct Menu {
    items: Vec<(String, bool)>,
    at: Area,
    on: Option<usize>,
}
const ROW: f32 = 30.0;
const GAP: f32 = 11.0;

impl Menu {
    fn height(items: &[(String, bool)]) -> f32 {
        12.0 + items.iter().map(|(t, _)| if t.is_empty() { GAP } else { ROW }).sum::<f32>()
    }
    fn row_at(&self, y: f32) -> Option<usize> {
        let mut top = 6.0;
        for (i, (t, _)) in self.items.iter().enumerate() {
            let h = if t.is_empty() { GAP } else { ROW };
            if y >= top && y < top + h {
                return (!t.is_empty()).then_some(i);
            }
            top += h;
        }
        None
    }
    fn draw(&self, scale: f32) -> Sheet {
        let (w, h) = (self.at.w / scale, self.at.h / scale);
        let mut c = Canvas::new(w, h, scale, 0.0, 0.0);
        let mut p = Path::new();
        p.round_rect(0.0, 0.0, w, h, 12.0);
        c.fill(&p, draw::WHITE.alpha(0.16));
        let mut p = Path::new();
        p.round_rect(1.0, 1.0, w - 2.0, h - 2.0, 11.0);
        c.fill(&p, Color::hex(0x120D0B));
        let mut top = 6.0;
        for (i, (t, on)) in self.items.iter().enumerate() {
            if t.is_empty() {
                let mut p = Path::new();
                p.round_rect(10.0, top + GAP / 2.0, w - 20.0, 1.0, 0.0);
                c.fill(&p, draw::WHITE.alpha(0.12));
                top += GAP;
                continue;
            }
            if self.on == Some(i) {
                let mut p = Path::new();
                p.round_rect(6.0, top, w - 12.0, ROW, 7.0);
                c.fill(&p, draw::WHITE.alpha(0.12));
            }
            if *on {
                let mut p = Path::new();
                p.circle(18.0, top + ROW / 2.0, 3.0);
                c.fill(&p, notch_core::panel::ORANGE);
            }
            text::draw(&mut c, t, style(13.0, 480.0, 100.0), draw::WHITE, 30.0, top + ROW / 2.0 - 6.5, 13.0, Align::Left);
            top += ROW;
        }
        let b = c.finish();
        Sheet { w: b.w, h: b.h, px: b.px }
    }
}

/// Opening or closing: which way, and since when.
struct Play {
    moves: Moves,
    from: Instant,
    opening: bool,
}

pub struct Linux {
    win: Box<dyn Windows>,
    bus: Option<Bus>,
    timers: Vec<(Instant, Timer)>,
    notch: Option<(Look, Sheet, Strip)>,
    follow: Option<Area>,
    scene: Option<Scene>,
    play: Option<Play>,
    menu: Option<Menu>,
    /// When the first picture of everything that moves was shown.
    since: Instant,
    hidden_notch: bool,
}

impl Linux {
    fn step(&self) -> usize {
        (self.since.elapsed().as_millis() / STEP_MS as u128) as usize
    }
    /// The next picture is due: soon while the panel opens, eight times a second for icons, and
    /// never while everything is still.
    fn plan(&mut self) {
        let moves = |s: &Strip| s.frames.len() > 1;
        let ms = if self.play.is_some() {
            16
        } else if self.scene.as_ref().is_some_and(Scene::moves) || (!self.hidden_notch && self.notch.as_ref().is_some_and(|n| n.0.shown == Shown::Icons && moves(&n.2))) {
            STEP_MS - (self.since.elapsed().as_millis() % STEP_MS as u128) as u32
        } else {
            return self.no_timer(Timer::Step);
        };
        self.timer(Timer::Step, ms.max(1));
    }

    fn show_notch(&mut self, whole: bool) {
        let step = self.step();
        let Some((look, base, strip)) = &self.notch else { return };
        if self.hidden_notch || matches!(look.shown, Shown::Nothing) {
            return;
        }
        let place = if look.shown == Shown::Thin { look.thin } else { self.follow.unwrap_or(look.icons) };
        let halo = HALO * look.scale;
        let at = Area::new(place.x - halo, place.y - halo, base.w as f32, base.h as f32);
        let mut sheet = base.clone();
        let mut dirty = None;
        if look.shown != Shown::Thin {
            let f = &strip.frames[step % strip.frames.len()];
            sheet.lay(f, strip.x, strip.y, 1.0);
            dirty = Some((strip.x, strip.y, f.w as i32, f.h as i32));
        }
        self.win.show(Which::Notch, at, &sheet, dirty.filter(|_| !whole));
    }

    fn show_panel(&mut self) {
        let step = self.step();
        let Some(scene) = &mut self.scene else { return };
        let (k, whole) = match &self.play {
            Some(p) => {
                let t = p.from.elapsed().as_secs_f64();
                let v = if t >= p.moves.end { p.moves.to } else { p.moves.at(t) };
                (if p.opening { v } else { 1.0 - v }, true)
            }
            None => (1.0, false),
        };
        let sheet = scene.at(k, step);
        let dirty = scene.strips.iter().filter(|s| s.frames.len() > 1).map(|s| (s.x, s.y, s.x + s.frames[0].w as i32, s.y + s.frames[0].h as i32)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
        let at = scene.window();
        self.win.show(Which::Panel, at, &sheet, dirty.filter(|_| !whole).map(|d| (d.0, d.1, d.2 - d.0, d.3 - d.1)));
    }

    /// The time for the next picture has come.
    fn next_picture(&mut self) {
        let over = self.play.as_ref().is_some_and(|p| p.from.elapsed().as_secs_f64() >= p.moves.end);
        if over {
            let opened = self.play.as_ref().is_some_and(|p| p.opening);
            self.play = None;
            if opened {
                // The panel covers the closed notch now, whose movement can rest.
                self.show_whole_panel();
                if self.scene.as_ref().is_some_and(|s| s.window().touches(&self.notch.as_ref().map_or(Area::default(), |n| n.0.icons))) {
                    self.hidden_notch = true;
                    self.win.hide(Which::Notch);
                }
            } else {
                self.win.hide(Which::Panel);
                self.scene = None;
            }
        } else if self.scene.is_some() {
            self.show_panel();
        }
        if self.play.is_none() && self.scene.is_none() && !self.hidden_notch {
            let n = self.notch.as_ref().map_or(1, |n| n.2.frames.len());
            if n < 2 || !self.win.step(self.step() % n) {
                self.show_notch(false);
            }
        }
        self.plan();
    }
    /// Each step of the closed notch's icon on its black ground, once.
    fn hand_over(&mut self) {
        let Some((look, base, strip)) = &self.notch else { return };
        if look.shown != Shown::Icons || strip.frames.len() < 2 {
            return self.win.keep((0, 0), &[]);
        }
        let (w, h) = (strip.frames[0].w, strip.frames[0].h);
        let pictures: Vec<Bitmap> = strip.frames.iter().map(|f| {
            let mut s = Sheet::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    let (bx, by) = (strip.x + x as i32, strip.y + y as i32);
                    if (0..base.w as i32).contains(&bx) && (0..base.h as i32).contains(&by) {
                        s.px[y * w + x] = base.px[by as usize * base.w + bx as usize];
                    }
                }
            }
            s.lay(f, 0, 0, 1.0);
            Bitmap { w, h, px: s.px }
        }).collect();
        self.win.keep((strip.x, strip.y), &pictures);
    }
    fn show_whole_panel(&mut self) {
        let step = self.step();
        if let Some(s) = &mut self.scene {
            let sheet = s.at(1.0, step);
            let at = s.window();
            self.win.show(Which::Panel, at, &sheet, None);
        }
    }

    /// While a menu is open, the pointer and the keys are its. Returns what's left for the notch.
    fn menu_takes(&mut self, e: Event) -> Option<Event> {
        let Some(m) = &mut self.menu else { return Some(e) };
        let scale = self.win.screen().scale;
        let inside = |m: &Menu, x: f32, y: f32| m.at.holds(x, y, 0.0).then(|| m.row_at((y - m.at.y) / scale)).flatten();
        let done = match e {
            Event::Move(x, y) => {
                let on = inside(m, x, y);
                if on != m.on {
                    m.on = on;
                    let sheet = m.draw(scale);
                    self.win.show(Which::Menu, m.at, &sheet, None);
                }
                return None;
            }
            Event::Press(x, y) | Event::Menu(x, y) if m.at.holds(x, y, 0.0) => return None,
            Event::Release(x, y) => {
                // The release of the press that opened it isn't a choice.
                let i = inside(m, x, y);
                if i.is_none() && m.at.holds(x, y, 0.0) {
                    return None;
                }
                i
            }
            Event::Press(..) | Event::Menu(..) | Event::Key(_) | Event::Unfocused | Event::Shortcut | Event::Locked(true) => None,
            Event::Left => {
                m.on = None;
                return None;
            }
            other => return Some(other),
        };
        self.menu = None;
        self.win.hide(Which::Menu);
        self.win.keyboard(false);
        Some(Event::Picked(done))
    }
}

impl Desk for Linux {
    type Window = Id;
    fn screen(&self) -> Screen {
        self.win.screen()
    }
    fn timer(&mut self, t: Timer, ms: u32) {
        self.timers.retain(|x| x.1 != t);
        self.timers.push((Instant::now() + Duration::from_millis(ms as u64), t));
    }
    fn no_timer(&mut self, t: Timer) {
        self.timers.retain(|x| x.1 != t);
    }
    fn closed(&mut self, look: &Look, _gently: bool) {
        let bitmap = |b: Bitmap| Sheet { w: b.w, h: b.h, px: b.px };
        let still = Strip { frames: vec![Bitmap { w: 0, h: 0, px: Vec::new() }], x: 0, y: 0 };
        let (sheet, strip) = match look.shown {
            Shown::Nothing => {
                self.notch = Some((look.clone(), Sheet::new(0, 0), still));
                self.win.hide(Which::Notch);
                return self.plan();
            }
            Shown::Thin => (bitmap(draw::thin(look.state, look.edge, (look.left.0 as f32).max(1.0), look.scale)), still),
            _ => {
                // The same movement goes on where only a number changed.
                let same = self.notch.take().filter(|(l, _, _)| (l.state, l.edge, l.moving, l.scale, l.number.is_some()) == (look.state, look.edge, look.moving, look.scale, look.number.is_some()) && matches!(l.shown, Shown::Icons | Shown::Open));
                let (at, _, _) = draw::closed_places(look.edge, look.number.as_deref());
                let s = match same {
                    Some((_, _, s)) if look.number.is_none() => s,
                    _ => strip(look.state, (at.0 + HALO, at.1 + HALO), 15.0, look.scale, look.moving),
                };
                (bitmap(draw::closed(look.state, look.edge, (look.left.0 as f32, look.left.1 as f32), look.number.as_deref(), look.scale)), s)
            }
        };
        self.notch = Some((look.clone(), sheet, strip));
        if look.shown != Shown::Open {
            self.hidden_notch = false;
        }
        self.show_notch(true);
        self.hand_over();
        self.plan();
    }
    fn open(&mut self, o: Opening) {
        let mut scene = Scene::new(o.edge, o.scale, o.open, o.closed, o.page, o.moving);
        let sheet = scene.at(if o.gently { 0.0 } else { 1.0 }, self.step());
        self.win.show(Which::Panel, scene.window(), &sheet, None);
        self.scene = Some(scene);
        self.play = o.gently.then(|| Play { moves: OPEN.moves(0.0, 1.0), from: Instant::now(), opening: true });
        self.plan();
    }
    fn page(&mut self, page: &Panel, moving: bool) {
        if let Some(s) = &mut self.scene {
            s.set(page, moving);
        }
        if self.play.is_none() {
            self.show_whole_panel();
        }
        self.plan();
    }
    fn mark(&mut self, mark: Option<(Bitmap, f32, f32)>) {
        if let Some(s) = &mut self.scene {
            s.mark(mark);
        }
        if self.play.is_none() {
            self.show_whole_panel();
        }
    }
    fn shut(&mut self, to: Option<Area>, gently: bool) -> u32 {
        self.hidden_notch = false;
        let Some(s) = &mut self.scene else { return 0 };
        s.mark(None);
        s.close_into(to);
        if gently {
            let moves = CLOSE.moves(0.0, 1.0);
            let ms = (moves.end * 1000.0) as u32 + 40;
            self.play = Some(Play { moves, from: Instant::now(), opening: false });
            self.plan();
            return ms;
        }
        self.play = None;
        self.scene = None;
        self.win.hide(Which::Panel);
        self.plan();
        0
    }
    fn gone(&mut self) {
        if self.scene.take().is_some() {
            self.play = None;
            self.win.hide(Which::Panel);
            self.plan();
        }
        // What the panel used goes back to the system, where the C library can do that.
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0)
        };
    }
    fn touch(&mut self, at: Option<Area>, panel: bool) {
        self.win.input(if panel { Which::Panel } else { Which::Notch }, at);
        self.win.input(if panel { Which::Notch } else { Which::Panel }, None);
    }
    fn follow(&mut self, at: Area) {
        self.follow = Some(at);
        self.show_notch(true);
        self.win.input(Which::Notch, Some(at));
        self.follow = None;
    }
    fn widget(&mut self, w: Option<&Wish>) {
        if let Some(b) = &mut self.bus {
            b.show(w);
        }
    }
    fn widget_at(&self) -> Option<Area> {
        let (x, y) = self.bus.as_ref()?.clicked?;
        Some(Area::new(x, y, 0.0, 0.0))
    }
    fn under(&mut self, at: Area) -> (bool, bool) {
        self.win.under(at)
    }
    fn front(&self) -> Option<Id> {
        self.win.front()
    }
    fn find(&self, pid: u32) -> Option<Id> {
        self.win.find(&unix::family(pid))
    }
    fn raise(&mut self, w: Id) {
        self.win.raise(w);
    }
    fn keyboard(&mut self, take: bool) {
        self.win.keyboard(take);
    }
    fn menu(&mut self, x: f32, y: f32, items: Vec<(String, bool)>) {
        let s = self.win.screen();
        let k = s.scale;
        let wide = items.iter().map(|(t, _)| text::width(t, style(13.0, 480.0, 100.0))).fold(0.0, f32::max);
        let (w, h) = (((wide + 52.0).max(160.0) * k).ceil(), (Menu::height(&items) * k).ceil());
        let at = Area::new(x.min(s.all.x + s.all.w - w).max(s.all.x), if y + h > s.all.y + s.all.h { y - h } else { y }, w, h);
        let m = Menu { items, at, on: None };
        let sheet = m.draw(k);
        self.win.show(Which::Menu, at, &sheet, None);
        // Everything outside it closes it, so for as long as it's open, everything is its.
        self.win.input(Which::Menu, Some(at));
        self.win.keyboard(true);
        self.menu = Some(m);
    }
}

fn browse(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// GNOME's and KDE's own wish for less movement.
fn wants_still() -> bool {
    let says = |cmd: &str, args: &[&str], what: &str| std::process::Command::new(cmd).args(args).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == what);
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_uppercase();
    if desktop.contains("KDE") {
        let file = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"), Into::into).join("kdeglobals");
        return std::fs::read_to_string(file).is_ok_and(|t| t.lines().any(|l| l.replace(' ', "") == "AnimationDurationFactor=0"));
    }
    says("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"], "false")
}

pub fn run(options: Options) -> i32 {
    if options.quit {
        unix::knock(b"q");
        return 0;
    }
    if options.replace {
        unix::knock(b"q");
    } else if options.open && options.demo.is_none() && unix::knock(b"o") {
        // Bound to a key of the person's choice, this opens the panel of the one that's running.
        return 0;
    }
    let door = if options.demo.is_none() {
        match unix::claim(Duration::from_secs(if options.replace { 10 } else { 2 })) {
            Some(d) => Some(d),
            None => return 0,
        }
    } else {
        None
    };
    text::use_system_fonts(unix::find_font);
    // Its own protocol where the desktop offers one for things at the screen's edge. Elsewhere,
    // and that includes GNOME, X11, which every desktop still has.
    let win: Box<dyn Windows> = match wayland::Wayland::new() {
        Ok(w) => Box::new(w),
        Err(why) => match x11::X11::new() {
            Ok(x) => Box::new(x),
            Err(e) => {
                crate::log(&format!("no screen to show anything on ({why}; {e})"));
                return 1;
            }
        },
    };
    let bus = Bus::new().map_err(|e| crate::log(&format!("no tray icon and no word of a locked screen: {e}"))).ok();
    let desk = Linux { win, bus, timers: Vec::new(), notch: None, follow: None, scene: None, play: None, menu: None, since: Instant::now(), hidden_notch: false };
    let live = options.demo.is_none();
    let (tell, told) = mpsc::channel::<Event>();
    let Ok((wake, mut woken)) = UnixStream::pair() else { return 1 };
    let _ = (woken.set_nonblocking(true), wake.set_nonblocking(true));
    let teller = |tell: mpsc::Sender<Event>, wake: &UnixStream| {
        let wake = wake.try_clone().expect("a second handle");
        move |e: Event| {
            let _ = tell.send(e);
            let _ = (&wake).write(&[1]);
        }
    };
    let mut app = App::new(desk, WallClock, options, wants_still());
    app.open_app = || crate::desk::open_app_or(browse);
    app.start();
    if live {
        unix::follow(teller(tell.clone(), &wake));
    }
    if let Some(d) = door {
        unix::listen(d, teller(tell.clone(), &wake));
    }
    let mut events = Vec::new();
    loop {
        let now = Instant::now();
        let next = app.desk.timers.iter().map(|t| t.0).min();
        let timeout = next.map_or(-1, |t| t.saturating_duration_since(now).as_micros().div_ceil(1000) as i32);
        let mut fds = [libc::pollfd { fd: woken.as_raw_fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: app.desk.win.fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: app.desk.bus.as_ref().map_or(-1, Bus::fd), events: libc::POLLIN, revents: 0 }];
        let woken_by = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        // The next picture of an icon, and nothing else: that's eight times a second, so it takes
        // the shortest way.
        if woken_by == 0 && events.is_empty() && !app.desk.timers.iter().any(|t| t.1 != Timer::Step && t.0 <= Instant::now()) {
            if app.desk.timers.iter().any(|t| t.1 == Timer::Step && t.0 <= Instant::now()) {
                app.desk.timers.retain(|t| t.1 != Timer::Step);
                app.desk.next_picture();
                app.desk.win.flush();
            }
            continue;
        }
        if fds[0].revents != 0 {
            let _ = woken.read(&mut [0u8; 64]);
        }
        events.extend(told.try_iter());
        if !app.desk.win.dispatch(&mut events) {
            // The desktop session has ended.
            break;
        }
        if let Some(b) = &mut app.desk.bus {
            if fds[2].revents != 0 && !b.dispatch(&mut events) {
                app.desk.bus = None;
            }
        }
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut app.desk.timers).into_iter().partition(|t| t.0 <= now);
        app.desk.timers = later;
        events.extend(due.into_iter().map(|t| Event::Timer(t.1)));
        for e in std::mem::take(&mut events) {
            if matches!(e, Event::Timer(Timer::Step)) {
                app.desk.next_picture();
                continue;
            }
            let Some(e) = app.desk.menu_takes(e) else { continue };
            if !app.handle(e) {
                unix::leave();
                return 0;
            }
        }
        // What was asked of the desktop goes out before the next sleep.
        if !app.desk.win.dispatch(&mut events) {
            break;
        }
    }
    unix::leave();
    0
}
