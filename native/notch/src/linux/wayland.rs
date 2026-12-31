//! The notch's windows on Wayland, where the desktop has a layer for things at the screen's edge
//! (wlr-layer-shell: KDE, Sway, Hyprland, COSMIC and others). They lie above windows and below
//! full screen ones, so the desktop itself hides them there.
//!
//! Wayland tells a program nothing about other programs' windows. Some desktops at least say that
//! one is maximised or full screen (wlr-foreign-toplevel). Where they don't, the notch takes it
//! that something is always beneath it, and stays a thin line. "Stay" in the settings changes that.

use super::{Id, Which, Windows};
use crate::desk::scene::Sheet;
use crate::desk::{Event, Key, Screen};
use notch_core::place::Area;
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use wayland_client::backend::{ObjectId, WaylandError};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{zwlr_foreign_toplevel_handle_v1 as handle, zwlr_foreign_toplevel_manager_v1 as manager};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer};

/// Shared memory with one picture in it.
struct Buffer {
    buffer: wl_buffer::WlBuffer,
    map: *mut u8,
    size: usize,
    w: usize,
    h: usize,
    /// The desktop has finished with it.
    free: bool,
}
impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
        unsafe { libc::munmap(self.map.cast(), self.size) };
    }
}

struct Pane {
    surface: wl_surface::WlSurface,
    layer: layer::ZwlrLayerSurfaceV1,
    at: Area,
    buffers: Vec<Buffer>,
}
impl Drop for Pane {
    fn drop(&mut self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

#[derive(Default)]
struct Heard {
    out: Vec<Event>,
    /// The size the desktop gave a surface, once it did.
    sizes: HashMap<ObjectId, (u32, u32)>,
    closed: Vec<ObjectId>,
    released: Vec<ObjectId>,
    scale: i32,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// The surface under the pointer, and where on it.
    over: Option<(ObjectId, f64, f64)>,
    shift: bool,
    windows: HashMap<ObjectId, (bool, bool, bool)>,
    /// Where each of our surfaces stands, and whether it's the menu.
    places: HashMap<ObjectId, (Area, bool)>,
    /// The screen changed: it's measured again.
    screen: bool,
}

impl Heard {
    fn pointer_at(&self) -> Option<(f32, f32)> {
        let (id, x, y) = self.over.as_ref()?;
        let (at, _) = self.places.get(id)?;
        let k = self.scale.max(1) as f32;
        Some((at.x + *x as f32 * k, at.y + *y as f32 * k))
    }
}

pub struct Wayland {
    conn: Connection,
    queue: EventQueue<Heard>,
    qh: QueueHandle<Heard>,
    heard: Heard,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    shell: shell::ZwlrLayerShellV1,
    panes: [Option<Pane>; 3],
    inputs: [Option<Area>; 3],
    keys: bool,
    screen: Screen,
    /// The desktop tells about other windows; and it puts them side by side over everything.
    sees: bool,
    tiles: bool,
}

type Any<T> = Result<T, Box<dyn std::error::Error>>;

impl Wayland {
    pub fn new() -> Any<Wayland> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<Heard>(&conn)?;
        let qh = queue.handle();
        let shell: shell::ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ()).map_err(|_| "this desktop has no place at the screen's edge")?;
        let compositor = globals.bind(&qh, 3..=6, ())?;
        let shm = globals.bind(&qh, 1..=1, ())?;
        let _seat: Option<wl_seat::WlSeat> = globals.bind(&qh, 1..=5, ()).ok();
        let _output: Option<wl_output::WlOutput> = globals.bind(&qh, 2..=4, ()).ok();
        let sees = globals.bind::<manager::ZwlrForeignToplevelManagerV1, _, _>(&qh, 1..=3, ()).is_ok();
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
        let tiles = ["sway", "hyprland", "river", "niri", "i3"].iter().any(|d| desktop.contains(d));
        let mut w = Wayland { conn, queue, qh, heard: Heard { scale: 1, ..Default::default() }, compositor, shm, shell, panes: [None, None, None], inputs: [None; 3], keys: false, screen: Screen::default(), sees, tiles };
        w.queue.roundtrip(&mut w.heard)?;
        w.screen = w.measure()?;
        Ok(w)
    }

    /// A surface that wants all the room there is is told how much that is. Positions are counted
    /// from where the desktop's own bars end.
    fn measure(&mut self) -> Any<Screen> {
        let p = self.pane(None)?;
        let (w, h) = self.heard.sizes.get(&p.layer.id()).copied().unwrap_or((1920, 1080));
        let k = self.heard.scale.max(1) as f32;
        let all = Area::new(0.0, 0.0, w as f32 * k, h as f32 * k);
        Ok(Screen { all, free: all, scale: k, camera: None })
    }

    /// Makes a window there, or one that fills the free room and shows nothing.
    fn pane(&mut self, at: Option<(Area, bool)>) -> Any<Pane> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let l = self.shell.get_layer_surface(&surface, None, shell::Layer::Top, "claude-nonstop".into(), &self.qh, ());
        let k = self.heard.scale.max(1) as f32;
        match at {
            Some((a, keys)) => {
                l.set_anchor(layer::Anchor::Top | layer::Anchor::Left);
                l.set_size((a.w / k).ceil() as u32, (a.h / k).ceil() as u32);
                l.set_margin((a.y / k) as i32, 0, 0, (a.x / k) as i32);
                if keys {
                    l.set_keyboard_interactivity(layer::KeyboardInteractivity::Exclusive);
                }
            }
            None => l.set_anchor(layer::Anchor::Top | layer::Anchor::Left | layer::Anchor::Bottom | layer::Anchor::Right),
        }
        let empty = self.compositor.create_region(&self.qh, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        surface.commit();
        let p = Pane { surface, layer: l, at: at.map_or(Area::default(), |a| a.0), buffers: Vec::new() };
        for _ in 0..20 {
            self.queue.roundtrip(&mut self.heard)?;
            if self.heard.sizes.contains_key(&p.layer.id()) {
                return Ok(p);
            }
        }
        Err("the desktop gave no room".into())
    }

    fn buffer(&self, w: usize, h: usize) -> Any<Buffer> {
        let size = w * h * 4;
        unsafe {
            let fd = libc::memfd_create(c"claude-nonstop".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), size as libc::off_t) != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let map = libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0);
            if map == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error().into());
            }
            let pool = self.shm.create_pool(fd.as_fd(), size as i32, &self.qh, ());
            let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888, &self.qh, ());
            pool.destroy();
            Ok(Buffer { buffer, map: map.cast(), size, w, h, free: false })
        }
    }

    fn try_show(&mut self, which: Which, at: Area, sheet: &Sheet, dirty: Option<(i32, i32, i32, i32)>) -> Any<()> {
        let n = which as usize;
        if sheet.w == 0 || sheet.h == 0 {
            return Ok(());
        }
        let k = self.heard.scale.max(1);
        if self.panes[n].is_none() {
            let p = self.pane(Some((at, self.keys)))?;
            self.heard.places.insert(p.surface.id(), (at, which == Which::Menu));
            self.panes[n] = Some(p);
            self.region(which);
        }
        let released = std::mem::take(&mut self.heard.released);
        for p in self.panes.iter_mut().flatten() {
            for b in &mut p.buffers {
                b.free |= released.contains(&b.buffer.id());
            }
        }
        let place = self.panes[n].as_mut().and_then(|p| {
            let i = p.buffers.iter().position(|b| b.free && b.w == sheet.w && b.h == sheet.h);
            i.map(|i| p.buffers.swap_remove(i))
        });
        let mut b = match place {
            Some(b) => b,
            None => self.buffer(sheet.w, sheet.h)?,
        };
        b.free = false;
        unsafe { std::ptr::copy_nonoverlapping(sheet.px.as_ptr().cast::<u8>(), b.map, sheet.px.len() * 4) };
        let p = self.panes[n].as_mut().expect("made above");
        if p.at != at {
            p.layer.set_size((at.w / k as f32).ceil() as u32, (at.h / k as f32).ceil() as u32);
            p.layer.set_margin((at.y / k as f32) as i32, 0, 0, (at.x / k as f32) as i32);
            p.at = at;
            self.heard.places.insert(p.surface.id(), (at, which == Which::Menu));
        }
        p.surface.set_buffer_scale(k);
        p.surface.attach(Some(&b.buffer), 0, 0);
        let (x, y, w, h) = dirty.unwrap_or((0, 0, sheet.w as i32, sheet.h as i32));
        p.surface.damage_buffer(x, y, w, h);
        p.surface.commit();
        p.buffers.retain(|o| o.w == sheet.w && o.h == sheet.h);
        p.buffers.push(b);
        if p.buffers.len() > 3 {
            p.buffers.remove(0);
        }
        Ok(())
    }

    fn region(&mut self, which: Which) {
        let k = self.heard.scale.max(1) as f32;
        if let Some(p) = &self.panes[which as usize] {
            let r = self.compositor.create_region(&self.qh, ());
            if let Some(a) = self.inputs[which as usize] {
                r.add(((a.x - p.at.x) / k) as i32, ((a.y - p.at.y) / k) as i32, (a.w / k) as i32, (a.h / k) as i32);
            }
            p.surface.set_input_region(Some(&r));
            p.surface.commit();
            r.destroy();
        }
    }
}

impl Windows for Wayland {
    fn fd(&self) -> RawFd {
        self.conn.as_fd().as_raw_fd()
    }
    fn dispatch(&mut self, out: &mut Vec<Event>) -> bool {
        let _ = self.queue.dispatch_pending(&mut self.heard);
        if let Some(g) = self.queue.prepare_read() {
            match g.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return false,
            }
        }
        if self.queue.dispatch_pending(&mut self.heard).is_err() {
            return false;
        }
        if std::mem::take(&mut self.heard.screen) {
            if let Ok(s) = self.measure() {
                if s != self.screen {
                    self.screen = s;
                    self.heard.out.push(Event::Screen);
                }
            }
        }
        for id in std::mem::take(&mut self.heard.closed) {
            for p in &mut self.panes {
                if p.as_ref().is_some_and(|p| p.layer.id() == id) {
                    *p = None;
                }
            }
        }
        out.append(&mut self.heard.out);
        !matches!(self.conn.flush(), Err(WaylandError::Protocol(_)))
    }
    fn flush(&mut self) {
        // What the desktop has given back is wanted for the next picture.
        let _ = self.queue.dispatch_pending(&mut self.heard);
        let _ = self.conn.flush();
    }
    fn screen(&self) -> Screen {
        self.screen
    }
    fn show(&mut self, which: Which, at: Area, sheet: &Sheet, dirty: Option<(i32, i32, i32, i32)>) {
        if let Err(e) = self.try_show(which, at, sheet, dirty) {
            crate::log(&format!("couldn't show the {which:?}: {e}"));
        }
    }
    fn hide(&mut self, which: Which) {
        if let Some(p) = self.panes[which as usize].take() {
            self.heard.places.remove(&p.surface.id());
            self.heard.sizes.remove(&p.layer.id());
        }
    }
    fn input(&mut self, which: Which, at: Option<Area>) {
        if self.inputs[which as usize] != at {
            self.inputs[which as usize] = at;
            self.region(which);
        }
    }
    fn under(&mut self, _: Area) -> (bool, bool) {
        if !self.sees {
            return (true, false);
        }
        let front = self.heard.windows.values().filter(|w| w.0);
        front.fold((false, false), |(covered, full), (_, max, whole)| (covered || *max || *whole || self.tiles, full || *whole))
    }
    // Nobody may know which window belongs to which program here.
    fn front(&self) -> Option<Id> {
        None
    }
    fn find(&self, _: &[u32]) -> Option<Id> {
        None
    }
    fn raise(&mut self, _: Id) {}
    fn keyboard(&mut self, take: bool) {
        self.keys = take;
        let how = if take { layer::KeyboardInteractivity::Exclusive } else { layer::KeyboardInteractivity::None };
        for p in self.panes[1..].iter().flatten() {
            p.layer.set_keyboard_interactivity(how);
            p.surface.commit();
        }
    }
}

// ------------------------------------------------------------------ what the desktop says

delegate_noop!(Heard: ignore wl_compositor::WlCompositor);
delegate_noop!(Heard: ignore wl_region::WlRegion);
delegate_noop!(Heard: ignore wl_shm::WlShm);
delegate_noop!(Heard: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Heard: ignore wl_surface::WlSurface);
delegate_noop!(Heard: ignore shell::ZwlrLayerShellV1);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Heard {
    fn event(_: &mut Heard, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Heard>) {}
}
impl Dispatch<wl_buffer::WlBuffer, ()> for Heard {
    fn event(h: &mut Heard, b: &wl_buffer::WlBuffer, e: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        if matches!(e, wl_buffer::Event::Release) {
            h.released.push(b.id());
        }
    }
}
impl Dispatch<layer::ZwlrLayerSurfaceV1, ()> for Heard {
    fn event(h: &mut Heard, l: &layer::ZwlrLayerSurfaceV1, e: layer::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        match e {
            layer::Event::Configure { serial, width, height } => {
                l.ack_configure(serial);
                h.sizes.insert(l.id(), (width, height));
            }
            layer::Event::Closed => h.closed.push(l.id()),
            _ => {}
        }
    }
}
impl Dispatch<wl_output::WlOutput, ()> for Heard {
    fn event(h: &mut Heard, _: &wl_output::WlOutput, e: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        match e {
            wl_output::Event::Scale { factor } => h.scale = factor,
            wl_output::Event::Done => h.screen = true,
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for Heard {
    fn event(h: &mut Heard, s: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, q: &QueueHandle<Heard>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if c.contains(wl_seat::Capability::Pointer) && h.pointer.is_none() {
                h.pointer = Some(s.get_pointer(q, ()));
            }
            if c.contains(wl_seat::Capability::Keyboard) && h.keyboard.is_none() {
                h.keyboard = Some(s.get_keyboard(q, ()));
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for Heard {
    fn event(h: &mut Heard, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        match e {
            wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } => {
                h.over = Some((surface.id(), surface_x, surface_y));
                if let Some((x, y)) = h.pointer_at() {
                    h.out.push(Event::Move(x, y));
                }
            }
            wl_pointer::Event::Leave { surface, .. } => {
                let menu = h.places.get(&surface.id()).is_some_and(|p| p.1);
                h.over = None;
                // Nobody tells of a press elsewhere, so leaving a menu closes it.
                h.out.push(if menu { Event::Unfocused } else { Event::Left });
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                if let Some(o) = &mut h.over {
                    (o.1, o.2) = (surface_x, surface_y);
                }
                if let Some((x, y)) = h.pointer_at() {
                    match h.out.last_mut() {
                        Some(last @ Event::Move(..)) => *last = Event::Move(x, y),
                        _ => h.out.push(Event::Move(x, y)),
                    }
                }
            }
            wl_pointer::Event::Button { button, state, .. } => {
                let Some((x, y)) = h.pointer_at() else { return };
                let down = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                // BTN_LEFT and BTN_RIGHT
                match (button, down) {
                    (0x110, true) => h.out.push(Event::Press(x, y)),
                    (0x110, false) => h.out.push(Event::Release(x, y)),
                    (0x111, false) => h.out.push(Event::Menu(x, y)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Heard {
    fn event(h: &mut Heard, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        match e {
            wl_keyboard::Event::Key { key, state, .. } => {
                let down = state == WEnum::Value(wl_keyboard::KeyState::Pressed);
                // Keys by their place on the keyboard, which is the same everywhere for these.
                match key {
                    42 | 54 => h.shift = down,
                    _ if !down => {}
                    1 => h.out.push(Event::Key(Key::Close)),
                    15 => h.out.push(Event::Key(if h.shift { Key::Back } else { Key::Next })),
                    106 | 108 => h.out.push(Event::Key(Key::Next)),
                    103 | 105 => h.out.push(Event::Key(Key::Back)),
                    28 | 57 | 96 => h.out.push(Event::Key(Key::Use)),
                    _ => {}
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                h.shift = false;
                h.out.push(Event::Unfocused);
            }
            _ => {}
        }
    }
}
impl Dispatch<manager::ZwlrForeignToplevelManagerV1, ()> for Heard {
    fn event(_: &mut Heard, _: &manager::ZwlrForeignToplevelManagerV1, _: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {}
    event_created_child!(Heard, manager::ZwlrForeignToplevelManagerV1, [manager::EVT_TOPLEVEL_OPCODE => (handle::ZwlrForeignToplevelHandleV1, ())]);
}
impl Dispatch<handle::ZwlrForeignToplevelHandleV1, ()> for Heard {
    fn event(h: &mut Heard, w: &handle::ZwlrForeignToplevelHandleV1, e: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
        match e {
            handle::Event::State { state } => {
                let has = |s: handle::State| state.as_chunks::<4>().0.iter().any(|c| u32::from_ne_bytes(*c) == s as u32);
                h.windows.insert(w.id(), (has(handle::State::Activated), has(handle::State::Maximized), has(handle::State::Fullscreen)));
            }
            handle::Event::Closed => {
                h.windows.remove(&w.id());
                w.destroy();
                h.out.push(Event::Under);
            }
            handle::Event::Done => h.out.push(Event::Under),
            _ => {}
        }
    }
}
