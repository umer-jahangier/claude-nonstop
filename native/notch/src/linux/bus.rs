//! D-Bus, as much of it as the notch needs: a tray icon that KDE and others show by themselves
//! and GNOME with its AppIndicator extension (StatusNotifierItem), and hearing that the screen was
//! locked. Written by hand: the usual crates bring an async runtime or a C library along.

use crate::desk::{Event, Wish};
use notch_core::raster::Bitmap;
use notch_core::widget;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

const ITEM: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PATH: &str = "/StatusNotifierItem";

/// Values as they go over the wire, in this computer's own order.
#[derive(Default, Clone)]
struct Out(Vec<u8>);
impl Out {
    fn align(&mut self, n: usize) -> &mut Out {
        while !self.0.len().is_multiple_of(n) {
            self.0.push(0);
        }
        self
    }
    fn u32(&mut self, v: u32) -> &mut Out {
        self.align(4).0.extend(v.to_ne_bytes());
        self
    }
    fn text(&mut self, s: &str) -> &mut Out {
        self.u32(s.len() as u32).0.extend(s.as_bytes());
        self.0.push(0);
        self
    }
    fn signature(&mut self, s: &str) -> &mut Out {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
        self
    }
    /// An array, whose length is known only once it's written.
    fn list(&mut self, align: usize, fill: impl FnOnce(&mut Out)) -> &mut Out {
        self.u32(0);
        let at = self.0.len() - 4;
        self.align(align);
        let from = self.0.len();
        fill(self);
        let n = (self.0.len() - from) as u32;
        self.0[at..at + 4].copy_from_slice(&n.to_ne_bytes());
        self
    }
}

struct In<'a> {
    b: &'a [u8],
    at: usize,
    big: bool,
}
impl In<'_> {
    fn align(&mut self, n: usize) {
        self.at = self.at.div_ceil(n) * n;
    }
    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let v: [u8; 4] = self.b.get(self.at..self.at + 4)?.try_into().ok()?;
        self.at += 4;
        Some(if self.big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) })
    }
    fn bytes(&mut self, n: usize) -> Option<String> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n + 1;
        Some(String::from_utf8_lossy(s).into_owned())
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        self.bytes(n)
    }
    fn signature(&mut self) -> Option<String> {
        let n = *self.b.get(self.at)? as usize;
        self.at += 1;
        self.bytes(n)
    }
}

#[derive(Default, Debug)]
struct Message {
    kind: u8,
    serial: u32,
    path: String,
    interface: String,
    member: String,
    sender: String,
    body: Vec<u8>,
    big: bool,
}

impl Message {
    /// Reads one from the front of what has arrived. The size is how much of it that was.
    fn read(b: &[u8]) -> Option<(Message, usize)> {
        let big = *b.first()? == b'B';
        let mut i = In { b, at: 4, big };
        let body = i.u32()? as usize;
        let serial = i.u32()?;
        let fields = i.u32()? as usize;
        let end = (16 + fields).div_ceil(8) * 8;
        let all = b.get(end..end + body)?;
        let mut m = Message { kind: *b.get(1)?, serial, body: all.to_vec(), big, ..Default::default() };
        while i.at < 16 + fields {
            i.align(8);
            let code = *b.get(i.at)?;
            i.at += 1;
            match i.signature()?.as_str() {
                "s" | "o" => {
                    let v = i.text()?;
                    match code {
                        1 => m.path = v,
                        2 => m.interface = v,
                        3 => m.member = v,
                        7 => m.sender = v,
                        _ => {}
                    }
                }
                "g" => {
                    i.signature()?;
                }
                "u" => {
                    i.u32()?;
                }
                _ => return None,
            }
        }
        Some((m, end + body))
    }
    fn args(&self) -> In<'_> {
        In { b: &self.body, at: 0, big: self.big }
    }
}

pub struct Bus {
    s: UnixStream,
    came: Vec<u8>,
    serial: u32,
    me: String,
    wish: Option<Wish>,
    /// Where the icon was clicked last, which is all Linux tells about its place.
    pub clicked: Option<(f32, f32)>,
}

impl Bus {
    pub fn new() -> io::Result<Bus> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_else(|_| format!("unix:path={}/bus", std::env::var("XDG_RUNTIME_DIR").unwrap_or_default()));
        let s = address
            .split(';')
            .find_map(|a| {
                let a = a.strip_prefix("unix:")?;
                let get = |k: &str| a.split(',').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
                if let Some(p) = get("path") {
                    return UnixStream::connect(p).ok();
                }
                #[cfg(target_os = "linux")]
                if let Some(p) = get("abstract") {
                    use std::os::linux::net::SocketAddrExt;
                    return UnixStream::connect_addr(&std::os::unix::net::SocketAddr::from_abstract_name(p).ok()?).ok();
                }
                None
            })
            .ok_or_else(|| io::Error::other("no session bus"))?;
        let mut bus = Bus { s, came: Vec::new(), serial: 0, me: String::new(), wish: None, clicked: None };
        let uid: String = unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        bus.s.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
        bus.s.write_all(format!("\0AUTH EXTERNAL {uid}\r\n").as_bytes())?;
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut one = [0u8; 1];
            bus.s.read_exact(&mut one)?;
            line.push(one[0]);
        }
        if !line.starts_with(b"OK") {
            return Err(io::Error::other("the session bus turned us away"));
        }
        bus.s.write_all(b"BEGIN\r\n")?;
        let hello = bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", "", Out::default())?;
        // Its answer comes first of all.
        while bus.me.is_empty() {
            bus.fill()?;
            while let Some((m, n)) = Message::read(&bus.came) {
                bus.came.drain(..n);
                if m.kind == 2 {
                    bus.me = m.args().text().unwrap_or_default();
                    break;
                }
            }
        }
        let _ = hello;
        for rule in ["type='signal',member='ActiveChanged',interface='org.freedesktop.ScreenSaver'", "type='signal',member='ActiveChanged',interface='org.gnome.ScreenSaver'", "type='signal',member='NameOwnerChanged',sender='org.freedesktop.DBus',arg0='org.kde.StatusNotifierWatcher'"] {
            let mut b = Out::default();
            b.text(rule);
            bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "AddMatch", "s", b)?;
        }
        bus.s.set_nonblocking(true)?;
        Ok(bus)
    }

    pub fn fd(&self) -> RawFd {
        self.s.as_raw_fd()
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut b = [0u8; 4096];
        match self.s.read(&mut b) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                self.came.extend(&b[..n]);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send(&mut self, kind: u8, reply_to: Option<u32>, to: &str, path: &str, interface: &str, member: &str, signature: &str, body: Out) -> io::Result<u32> {
        self.serial += 1;
        let mut o = Out(vec![if cfg!(target_endian = "big") { b'B' } else { b'l' }, kind, if kind == 1 { 0 } else { 1 }, 1]);
        o.u32(body.0.len() as u32).u32(self.serial);
        o.list(8, |o| {
            for (code, kind, v) in [(1u8, "o", path), (2, "s", interface), (3, "s", member), (6, "s", to)] {
                if !v.is_empty() {
                    o.align(8).0.push(code);
                    o.signature(kind).text(v);
                }
            }
            if let Some(r) = reply_to {
                o.align(8).0.push(5);
                o.signature("u").u32(r);
            }
            if !signature.is_empty() {
                o.align(8).0.push(8);
                o.signature("g").signature(signature);
            }
        });
        o.align(8).0.extend(body.0);
        // A desktop that doesn't read is given a moment, and then up.
        let mut left = &o.0[..];
        for _ in 0..200 {
            match self.s.write(left) {
                Ok(n) if n == left.len() => return Ok(self.serial),
                Ok(n) => left = &left[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    fn call(&mut self, to: &str, path: &str, interface: &str, member: &str, signature: &str, body: Out) -> io::Result<u32> {
        self.send(1, None, to, path, interface, member, signature, body)
    }
    fn answer(&mut self, m: &Message, signature: &str, body: Out) {
        let to = m.sender.clone();
        let _ = self.send(2, Some(m.serial), &to, "", "", "", signature, body);
    }

    // ------------------------------------------------------------- the tray icon

    pub fn show(&mut self, wish: Option<&Wish>) {
        let (had, has) = (self.wish.is_some(), wish.is_some());
        self.wish = wish.cloned();
        if has && !had {
            self.register();
        }
        if has || had {
            let mut b = Out::default();
            b.text(if has { "Active" } else { "Passive" });
            let _ = self.send(4, None, "", PATH, ITEM, "NewStatus", "s", b);
            for what in ["NewIcon", "NewToolTip"] {
                let _ = self.send(4, None, "", PATH, ITEM, what, "", Out::default());
            }
        }
    }
    fn register(&mut self) {
        let mut b = Out::default();
        b.text(&self.me.clone());
        let _ = self.call(WATCHER, "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem", "s", b);
    }

    fn pictures(&self) -> Vec<Bitmap> {
        self.wish.iter().flat_map(|w| [22, 32, 48].map(|px| widget::tray(w.view.state, (w.view.left.0.min(w.view.left.1)) as f32, true, px))).collect()
    }
    fn write_pictures(o: &mut Out, pictures: &[Bitmap]) {
        o.list(8, |o| {
            for p in pictures {
                o.align(8).u32(p.w as u32).u32(p.h as u32);
                // Red, green and blue as they are, not multiplied by the transparency.
                o.list(1, |o| {
                    for v in &p.px {
                        let a = v >> 24;
                        let c = |s: u32| ((v >> s & 0xFF) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
                        o.0.extend([a as u8, c(16), c(8), c(0)]);
                    }
                });
            }
        });
    }
    /// Writes a property as a variant. False when it isn't one of ours.
    fn property(&self, name: &str, o: &mut Out) -> bool {
        let words = self.wish.as_ref().map_or("claude-nonstop", |w| &w.words);
        match name {
            "Category" => o.signature("s").text("ApplicationStatus"),
            "Id" => o.signature("s").text("claude-nonstop"),
            "Title" => o.signature("s").text("claude-nonstop"),
            "Status" => o.signature("s").text(if self.wish.is_some() { "Active" } else { "Passive" }),
            "WindowId" => o.signature("i").u32(0),
            "IconName" | "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" | "IconThemePath" => o.signature("s").text(""),
            "ItemIsMenu" => o.signature("b").u32(0),
            "Menu" => o.signature("o").text("/NO_DBUSMENU"),
            "IconPixmap" => {
                o.signature("a(iiay)");
                Bus::write_pictures(o, &self.pictures());
                o
            }
            "OverlayIconPixmap" | "AttentionIconPixmap" => {
                o.signature("a(iiay)");
                Bus::write_pictures(o, &[]);
                o
            }
            "ToolTip" => {
                o.signature("(sa(iiay)ss)").align(8).text("");
                Bus::write_pictures(o, &[]);
                o.text("claude-nonstop").text(words)
            }
            _ => return false,
        };
        true
    }
    const NAMES: [&str; 15] = ["Category", "Id", "Title", "Status", "WindowId", "IconName", "OverlayIconName", "AttentionIconName", "AttentionMovieName", "ItemIsMenu", "Menu", "IconPixmap", "OverlayIconPixmap", "AttentionIconPixmap", "ToolTip"];

    /// Everything that has arrived. False when the bus is gone.
    pub fn dispatch(&mut self, out: &mut Vec<Event>) -> bool {
        loop {
            match self.fill() {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        while let Some((m, n)) = Message::read(&self.came) {
            self.came.drain(..n);
            self.hear(&m, out);
        }
        true
    }

    fn hear(&mut self, m: &Message, out: &mut Vec<Event>) {
        let mut a = m.args();
        match (m.kind, m.interface.as_str(), m.member.as_str()) {
            (4, _, "ActiveChanged") => out.push(Event::Locked(a.u32() == Some(1))),
            // The desktop's bar started, or started anew.
            (4, _, "NameOwnerChanged") => {
                let new = (a.text(), a.text(), a.text()).2;
                if self.wish.is_some() && new.is_some_and(|n| !n.is_empty()) {
                    self.register();
                }
            }
            (1, PROPERTIES, "Get") => {
                let name = (a.text(), a.text()).1.unwrap_or_default();
                let mut o = Out::default();
                if self.property(&name, &mut o) {
                    self.answer(m, "v", o);
                } else {
                    let to = m.sender.clone();
                    let mut b = Out::default();
                    b.text("No such property.");
                    let _ = self.send(3, Some(m.serial), &to, "", "", "", "s", b);
                }
            }
            (1, PROPERTIES, "GetAll") => {
                let mut o = Out::default();
                o.list(8, |o| {
                    for n in Bus::NAMES {
                        o.align(8).text(n);
                        self.property(n, o);
                    }
                });
                self.answer(m, "a{sv}", o);
            }
            (1, "org.freedesktop.DBus.Introspectable", _) => {
                let mut o = Out::default();
                o.text(&format!(r#"<node><interface name="{ITEM}">{}{}{}</interface></node>"#,
                    Bus::NAMES.iter().map(|n| format!(r#"<property name="{n}" type="{}" access="read"/>"#, match *n { "WindowId" => "i", "ItemIsMenu" => "b", "Menu" => "o", "ToolTip" => "(sa(iiay)ss)", n if n.ends_with("Pixmap") => "a(iiay)", _ => "s" })).collect::<String>(),
                    ["Activate", "SecondaryActivate", "ContextMenu"].map(|n| format!(r#"<method name="{n}"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>"#)).concat(),
                    r#"<signal name="NewIcon"/><signal name="NewToolTip"/><signal name="NewStatus"><arg name="status" type="s"/></signal>"#));
                self.answer(m, "s", o);
            }
            (1, _, "Activate" | "SecondaryActivate" | "ContextMenu") => {
                let at = (a.u32().unwrap_or(0) as i32 as f32, a.u32().unwrap_or(0) as i32 as f32);
                // Wayland gives 0, 0: nobody may know where the pointer is.
                self.clicked = (at != (0.0, 0.0)).then_some(at);
                self.answer(m, "", Out::default());
                out.push(if m.member == "ContextMenu" { Event::WidgetMenu(at.0, at.1) } else { Event::Widget { keyboard: false } });
            }
            (1, _, _) => self.answer(m, "", Out::default()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_read_as_it_was_written() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut bus = Bus { s: a, came: Vec::new(), serial: 6, me: ":1.5".into(), wish: None, clicked: None };
        let mut body = Out::default();
        body.text("hello").u32(7);
        bus.call("org.x", "/a/b", "org.x.I", "Say", "su", body).unwrap();
        let mut got = [0u8; 512];
        let n = b.read(&mut got).unwrap();
        let (m, size) = Message::read(&got[..n]).unwrap();
        assert_eq!((size, m.kind, m.serial), (n, 1, 7));
        assert_eq!((m.path.as_str(), m.interface.as_str(), m.member.as_str()), ("/a/b", "org.x.I", "Say"));
        let mut a = m.args();
        assert_eq!((a.text().unwrap(), a.u32().unwrap()), ("hello".into(), 7));
        assert!(Message::read(&got[..n - 1]).is_none(), "half a message waits for the rest");
    }
}
