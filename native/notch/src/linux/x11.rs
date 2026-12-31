//! The notch's windows on X11: ones the window manager leaves alone, with transparency, that feel
//! the pointer only where they're told to. This also serves GNOME on Wayland, which has no place
//! for things at the screen's edge. There nobody may know where other windows are, so the notch
//! takes it that something is always beneath it, and stays a thin line.

use super::{Id, Which, Windows};
use crate::desk::scene::Sheet;
use crate::desk::{Event, Key, Screen};
use notch_core::place::Area;
use notch_core::raster::Bitmap;
use std::os::fd::{AsRawFd, RawFd};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::SK;
use x11rb::protocol::xfixes::{ConnectionExt as _, RegionWrapper};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event as X;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Any<T> = Result<T, Box<dyn std::error::Error>>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW, _NET_CLIENT_LIST_STACKING, _NET_CURRENT_DESKTOP, _NET_WM_DESKTOP, _NET_WORKAREA,
        _NET_WM_STATE, _NET_WM_STATE_HIDDEN, _NET_WM_STATE_FULLSCREEN, _NET_WM_PID, _NET_WM_NAME, UTF8_STRING,
        _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_DESKTOP, _NET_WM_WINDOW_TYPE_DOCK,
    }
}

struct Pane {
    id: Window,
    gc: Gcontext,
    at: Area,
    shown: bool,
}

pub struct X11 {
    c: RustConnection,
    root: Window,
    a: Atoms,
    panes: Vec<Pane>,
    /// The window in front, which tells us when it moves.
    front: Window,
    before: Window,
    /// Other windows can't be seen from here.
    blind: bool,
    keys: Vec<(u8, Key)>,
    c_key: u8,
    /// The pictures of the closed notch's icon, kept by the X server, and where they go.
    kept: Vec<Pixmap>,
    kept_at: (i32, i32, u16, u16),
    screen: Screen,
}

impl X11 {
    pub fn new() -> Any<X11> {
        let (c, n) = RustConnection::connect(None)?;
        let s = c.setup().roots[n].clone();
        let root = s.root;
        let a = Atoms::new(&c)?.reply()?;
        c.xfixes_query_version(5, 0)?.reply()?;
        c.randr_query_version(1, 5)?.reply()?;
        // Pictures with transparency need a visual of 32 bits.
        let visual = s.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| &d.visuals).find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xFF0000).ok_or("no transparency")?.visual_id;
        let colors = c.generate_id()?;
        c.create_colormap(ColormapAlloc::NONE, colors, root, visual)?;
        let mut panes = Vec::new();
        for name in ["claude-nonstop notch", "claude-nonstop panel", "claude-nonstop menu"] {
            let id = c.generate_id()?;
            let set = CreateWindowAux::new().override_redirect(1).background_pixel(0).border_pixel(0).colormap(colors).event_mask(EventMask::POINTER_MOTION | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::LEAVE_WINDOW | EventMask::KEY_PRESS | EventMask::FOCUS_CHANGE | EventMask::VISIBILITY_CHANGE);
            c.create_window(32, id, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, visual, &set)?;
            c.change_property8(PropMode::REPLACE, id, a._NET_WM_NAME, a.UTF8_STRING, name.as_bytes())?;
            c.change_property8(PropMode::REPLACE, id, AtomEnum::WM_CLASS, AtomEnum::STRING, b"claude-nonstop-notch\0claude-nonstop\0")?;
            let gc = c.generate_id()?;
            c.create_gc(gc, id, &CreateGCAux::new().graphics_exposures(0))?;
            panes.push(Pane { id, gc, at: Area::default(), shown: false });
        }
        c.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY))?;
        c.randr_select_input(root, x11rb::protocol::randr::NotifyMask::SCREEN_CHANGE)?;
        // Which keys are Tab, Escape and so on, on this keyboard.
        let (low, high) = (c.setup().min_keycode, c.setup().max_keycode);
        let map = c.get_keyboard_mapping(low, high - low + 1)?.reply()?;
        let per = map.keysyms_per_keycode as usize;
        let code = |sym: u32| map.keysyms.chunks(per).position(|k| k.contains(&sym)).map_or(0, |i| low + i as u8);
        let keys = [(0xFF1B, Key::Close), (0xFF09, Key::Next), (0xFF53, Key::Next), (0xFF54, Key::Next), (0xFF51, Key::Back), (0xFF52, Key::Back), (0xFF0D, Key::Use), (0xFF8D, Key::Use), (0x20, Key::Use)].map(|(s, k)| (code(s), k)).to_vec();
        // Super + Alt + C, whether or not Num Lock and Caps Lock are on. Somebody else may have it.
        let c_key = code(0x63);
        for lock in [0u16, 2, 16, 18] {
            let _ = c.grab_key(false, root, ModMask::from(u16::from(ModMask::M4) | u16::from(ModMask::M1) | lock), c_key, GrabMode::ASYNC, GrabMode::ASYNC)?.check();
        }
        let blind = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let mut x = X11 { c, root, a, panes, front: 0, before: 0, blind, keys, c_key, kept: Vec::new(), kept_at: (0, 0, 0, 0), screen: Screen::default() };
        x.screen = x.measure();
        x.watch_front()?;
        x.c.flush()?;
        Ok(x)
    }

    fn numbers(&self, w: Window, what: Atom) -> Vec<u32> {
        self.c.get_property(false, w, what, AtomEnum::ANY, 0, 4096).ok().and_then(|r| r.reply().ok()).and_then(|r| Some(r.value32()?.collect())).unwrap_or_default()
    }

    fn measure(&self) -> Screen {
        let monitors = self.c.randr_get_monitors(self.root, true).ok().and_then(|r| r.reply().ok()).map(|r| r.monitors).unwrap_or_default();
        let all = monitors.iter().find(|m| m.primary).or(monitors.first()).map_or_else(
            || { let s = &self.c.setup().roots[0]; Area::new(0.0, 0.0, s.width_in_pixels as f32, s.height_in_pixels as f32) },
            |m| Area::new(m.x as f32, m.y as f32, m.width as f32, m.height as f32),
        );
        // One area for all screens together: only what it takes from this one counts.
        let desk = self.numbers(self.root, self.a._NET_CURRENT_DESKTOP).first().copied().unwrap_or(0) as usize;
        let work = self.numbers(self.root, self.a._NET_WORKAREA);
        let free = work.get(desk * 4..desk * 4 + 4).or(work.get(..4)).map_or(all, |w| {
            let w: Vec<f32> = w.iter().map(|v| *v as i32 as f32).collect();
            let (x, y) = (w[0].max(all.x), w[1].max(all.y));
            Area::new(x, y, (w[0] + w[2]).min(all.x + all.w) - x, (w[1] + w[3]).min(all.y + all.h) - y)
        });
        let free = if free.w > 200.0 && free.h > 200.0 { free } else { all };
        let dpi = x11rb::resource_manager::new_from_default(&self.c).ok().and_then(|d| d.get_value::<f32>("Xft.dpi", "").ok().flatten());
        let scale = std::env::var("GDK_SCALE").ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0).max(dpi.unwrap_or(96.0) / 96.0).clamp(1.0, 4.0);
        Screen { all, free, scale, camera: None }
    }

    fn watch_front(&mut self) -> Any<()> {
        let now = self.numbers(self.root, self.a._NET_ACTIVE_WINDOW).first().copied().unwrap_or(0);
        if now != self.front {
            let ours = |w: Window| self.panes.iter().any(|p| p.id == w);
            if self.front != 0 && !ours(self.front) {
                // It may be gone already, which is fine.
                self.c.change_window_attributes(self.front, &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT))?.ignore_error();
            }
            if now != 0 && !ours(now) {
                self.c.change_window_attributes(now, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE))?.ignore_error();
            }
            self.front = now;
        }
        Ok(())
    }

    /// Where a window really is on the screen, if it can be seen.
    fn area_of(&self, w: Window) -> Option<Area> {
        let g = self.c.get_geometry(w).ok()?;
        let at = self.c.translate_coordinates(w, self.root, 0, 0).ok()?;
        let m = self.c.get_window_attributes(w).ok()?;
        let (g, at, m) = (g.reply().ok()?, at.reply().ok()?, m.reply().ok()?);
        (m.map_state == MapState::VIEWABLE).then(|| Area::new(at.dst_x as f32, at.dst_y as f32, g.width as f32, g.height as f32))
    }

    fn try_keep(&mut self, at: (i32, i32), pictures: &[Bitmap]) -> Any<()> {
        for p in std::mem::take(&mut self.kept) {
            self.c.free_pixmap(p)?;
        }
        let pane = &self.panes[Which::Notch as usize];
        for b in pictures {
            let id = self.c.generate_id()?;
            self.c.create_pixmap(32, id, pane.id, b.w as u16, b.h as u16)?;
            let px: Vec<u8> = b.px.iter().flat_map(|v| v.to_ne_bytes()).collect();
            self.c.put_image(ImageFormat::Z_PIXMAP, id, pane.gc, b.w as u16, b.h as u16, 0, 0, 0, 32, &px)?;
            self.kept_at = (at.0, at.1, b.w as u16, b.h as u16);
            self.kept.push(id);
        }
        Ok(())
    }

    fn try_show(&mut self, which: Which, at: Area, sheet: &Sheet, dirty: Option<(i32, i32, i32, i32)>) -> Any<()> {
        let p = &mut self.panes[which as usize];
        let moved = p.at != at;
        if moved {
            self.c.configure_window(p.id, &ConfigureWindowAux::new().x(at.x as i32).y(at.y as i32).width(at.w.max(1.0) as u32).height(at.h.max(1.0) as u32).stack_mode(StackMode::ABOVE))?;
            p.at = at;
        }
        let fresh = !p.shown;
        if fresh {
            self.c.map_window(p.id)?;
            self.c.configure_window(p.id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
            p.shown = true;
        }
        let whole = (0, 0, sheet.w as i32, sheet.h as i32);
        let (x, y, w, h) = dirty.filter(|_| !moved && !fresh).unwrap_or(whole);
        let (x, y) = (x.max(0), y.max(0));
        let (w, h) = (w.min(sheet.w as i32 - x), h.min(sheet.h as i32 - y));
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        // As many rows at once as one request can carry.
        let rows = ((self.c.maximum_request_bytes().min(1 << 20) - 64) / (w as usize * 4)).max(1);
        for from in (y..y + h).step_by(rows) {
            let n = rows.min((y + h - from) as usize);
            let mut b = Vec::with_capacity(n * w as usize * 4);
            for row in from as usize..from as usize + n {
                for v in &sheet.px[row * sheet.w + x as usize..row * sheet.w + (x + w) as usize] {
                    b.extend(v.to_ne_bytes());
                }
            }
            self.c.put_image(ImageFormat::Z_PIXMAP, p.id, p.gc, w as u16, n as u16, x as i16, from as i16, 0, 32, &b)?;
        }
        Ok(())
    }
}

impl Windows for X11 {
    fn fd(&self) -> RawFd {
        self.c.stream().as_raw_fd()
    }

    fn dispatch(&mut self, out: &mut Vec<Event>) -> bool {
        let mut under = false;
        let mut screen = false;
        loop {
            let e = match self.c.poll_for_event() {
                Ok(Some(e)) => e,
                Ok(None) => break,
                Err(_) => return false,
            };
            match e {
                X::MotionNotify(m) => {
                    // Only where it is now matters, not every place it has been.
                    let at = Event::Move(m.root_x as f32, m.root_y as f32);
                    match out.last_mut() {
                        Some(last @ Event::Move(..)) => *last = at,
                        _ => out.push(at),
                    }
                }
                X::LeaveNotify(l) if l.mode == NotifyMode::NORMAL => out.push(Event::Left),
                X::ButtonPress(b) if b.detail == 1 => out.push(Event::Press(b.root_x as f32, b.root_y as f32)),
                X::ButtonRelease(b) if b.detail == 1 => out.push(Event::Release(b.root_x as f32, b.root_y as f32)),
                X::ButtonRelease(b) if b.detail == 3 => out.push(Event::Menu(b.root_x as f32, b.root_y as f32)),
                X::KeyPress(k) if k.detail == self.c_key && u16::from(k.state) & 0x48 == 0x48 => out.push(Event::Shortcut),
                X::KeyPress(k) => {
                    if let Some((_, key)) = self.keys.iter().find(|(c, _)| *c == k.detail && *c != 0) {
                        let back = *key == Key::Next && k.state.contains(KeyButMask::SHIFT);
                        out.push(Event::Key(if back { Key::Back } else { *key }));
                    }
                }
                X::FocusOut(f) if f.mode == NotifyMode::NORMAL => out.push(Event::Unfocused),
                // Window managers without a compositor may put others above it.
                X::VisibilityNotify(v) if v.state != Visibility::UNOBSCURED => {
                    let _ = self.c.configure_window(v.window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
                }
                X::PropertyNotify(p) if p.window == self.root => {
                    if p.atom == self.a._NET_WORKAREA {
                        screen = true;
                    }
                    under |= [self.a._NET_ACTIVE_WINDOW, self.a._NET_CLIENT_LIST_STACKING, self.a._NET_CURRENT_DESKTOP].contains(&p.atom);
                }
                X::PropertyNotify(p) => under |= p.atom == self.a._NET_WM_STATE,
                X::ConfigureNotify(e) if e.window == self.root => screen = true,
                X::ConfigureNotify(_) => under = true,
                X::RandrScreenChangeNotify(_) => screen = true,
                _ => {}
            }
        }
        if under {
            let _ = self.watch_front();
            out.push(Event::Under);
        }
        if screen {
            let now = self.measure();
            if now != self.screen {
                self.screen = now;
                out.push(Event::Screen);
            }
        }
        self.c.flush().is_ok()
    }

    fn flush(&mut self) {
        let _ = self.c.flush();
    }
    fn screen(&self) -> Screen {
        self.screen
    }
    fn show(&mut self, which: Which, at: Area, sheet: &Sheet, dirty: Option<(i32, i32, i32, i32)>) {
        let _ = self.try_show(which, at, sheet, dirty);
    }
    fn keep(&mut self, at: (i32, i32), pictures: &[Bitmap]) {
        if self.try_keep(at, pictures).is_err() {
            self.kept.clear();
        }
    }
    fn step(&mut self, which: usize) -> bool {
        let Some(from) = self.kept.get(which) else { return false };
        let (p, (x, y, w, h)) = (&self.panes[Which::Notch as usize], self.kept_at);
        self.c.copy_area(*from, p.id, p.gc, 0, 0, x as i16, y as i16, w, h).is_ok()
    }
    fn hide(&mut self, which: Which) {
        let p = &mut self.panes[which as usize];
        if p.shown {
            p.shown = false;
            let _ = self.c.unmap_window(p.id);
        }
    }
    fn input(&mut self, which: Which, at: Option<Area>) {
        let p = &self.panes[which as usize];
        let rect = at.map(|a| Rectangle { x: (a.x - p.at.x) as i16, y: (a.y - p.at.y) as i16, width: a.w as u16, height: a.h as u16 });
        if let Ok(r) = RegionWrapper::create_region(&self.c, rect.as_slice()) {
            let _ = self.c.xfixes_set_window_shape_region(p.id, SK::INPUT, 0, 0, r.region());
        }
    }

    fn under(&mut self, at: Area) -> (bool, bool) {
        if self.blind {
            return (true, false);
        }
        let states = |w: Window| self.numbers(w, self.a._NET_WM_STATE);
        let full = self.front != 0 && states(self.front).contains(&self.a._NET_WM_STATE_FULLSCREEN) && self.area_of(self.front).is_some_and(|a| a.touches(&self.screen.all));
        let desk = self.numbers(self.root, self.a._NET_CURRENT_DESKTOP).first().copied();
        let covered = self.numbers(self.root, self.a._NET_CLIENT_LIST_STACKING).into_iter().rev().any(|w| {
            let on = self.numbers(w, self.a._NET_WM_DESKTOP).first().copied();
            let kind = self.numbers(w, self.a._NET_WM_WINDOW_TYPE);
            !kind.contains(&self.a._NET_WM_WINDOW_TYPE_DESKTOP) && !kind.contains(&self.a._NET_WM_WINDOW_TYPE_DOCK) && (on.is_none() || on == Some(u32::MAX) || on == desk) && !states(w).contains(&self.a._NET_WM_STATE_HIDDEN) && self.area_of(w).is_some_and(|a| a.touches(&at))
        });
        (covered, full)
    }
    fn front(&self) -> Option<Id> {
        (self.front != 0).then_some(self.front)
    }
    fn find(&self, family: &[u32]) -> Option<Id> {
        let all: Vec<(u32, u32)> = self.numbers(self.root, self.a._NET_CLIENT_LIST_STACKING).into_iter().filter_map(|w| Some((w, *self.numbers(w, self.a._NET_WM_PID).first()?))).collect();
        family.iter().find_map(|p| all.iter().rev().find(|(_, pid)| pid == p)).map(|(w, _)| *w)
    }
    fn raise(&mut self, w: Id) {
        let e = ClientMessageEvent::new(32, w, self.a._NET_ACTIVE_WINDOW, [2u32, 0, 0, 0, 0]);
        let _ = self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
    }
    fn keyboard(&mut self, take: bool) {
        if take {
            self.before = self.c.get_input_focus().ok().and_then(|r| r.reply().ok()).map_or(0, |r| r.focus);
            let w = [Which::Menu, Which::Panel, Which::Notch].map(|w| &self.panes[w as usize]).into_iter().find(|p| p.shown).map(|p| p.id);
            if let Some(w) = w {
                let _ = self.c.set_input_focus(InputFocus::POINTER_ROOT, w, x11rb::CURRENT_TIME);
                // A press anywhere else closes a menu.
                if self.panes[Which::Menu as usize].shown {
                    let _ = self.c.grab_pointer(true, w, EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, x11rb::CURRENT_TIME);
                }
            }
        } else {
            let _ = self.c.ungrab_pointer(x11rb::CURRENT_TIME);
            if self.before > 1 {
                if let Ok(r) = self.c.set_input_focus(InputFocus::POINTER_ROOT, self.before, x11rb::CURRENT_TIME) {
                    r.ignore_error();
                }
            }
            self.before = 0;
        }
    }
}
