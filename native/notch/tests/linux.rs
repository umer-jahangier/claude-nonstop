//! The notch on a real X server, against a stand-in for the gateway: where it stands, what it
//! shows, where it feels the pointer, and that a click opens the panel and works in it. CI runs
//! it with Xvfb. NOTCH_PICTURES=<folder> keeps the pictures.
#![cfg(target_os = "linux")]

mod common;
use common::*;
use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

/// A window is found by its name alone, so only one notch may be there at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Server {
    c: RustConnection,
    root: Window,
    size: (i32, i32),
}
struct Seen {
    at: (i32, i32, i32, i32),
    px: Vec<u32>,
}
impl Seen {
    fn alpha(&self, x: i32, y: i32) -> u32 {
        self.px[(y * self.at.2 + x) as usize] >> 24
    }
}

impl Server {
    fn new() -> Server {
        let (c, n) = RustConnection::connect(None).expect("an X server");
        let s = &c.setup().roots[n];
        let (root, size) = (s.root, (s.width_in_pixels as i32, s.height_in_pixels as i32));
        Server { c, root, size }
    }
    /// The notch's window with this name, belonging to this process.
    fn window(&self, name: &str) -> Option<Window> {
        let title = self.c.intern_atom(false, b"_NET_WM_NAME").unwrap().reply().unwrap().atom;
        let all = self.c.query_tree(self.root).unwrap().reply().unwrap().children;
        all.into_iter().rev().find(|w| {
            let n = self.c.get_property(false, *w, title, AtomEnum::ANY, 0, 64).ok().and_then(|r| r.reply().ok());
            n.is_some_and(|n| n.value == name.as_bytes()) && self.c.get_window_attributes(*w).ok().and_then(|r| r.reply().ok()).is_some_and(|a| a.map_state == MapState::VIEWABLE)
        })
    }
    fn look(&self, name: &str) -> Option<Seen> {
        let w = self.window(name)?;
        let g = self.c.get_geometry(w).ok()?.reply().ok()?;
        let i = self.c.get_image(ImageFormat::Z_PIXMAP, w, 0, 0, g.width, g.height, !0).ok()?.reply().ok()?;
        let px = i.data.chunks(4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]])).collect();
        let s = Seen { at: (g.x as i32, g.y as i32, g.width as i32, g.height as i32), px };
        if let Some(dir) = std::env::var_os("NOTCH_PICTURES") {
            let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", s.at.2, s.at.3).into_bytes();
            for p in &s.px {
                out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
            }
            let n = std::fs::read_dir(&dir).map_or(0, |d| d.count());
            let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{n:02}-{}.pam", name.replace(' ', "-"))), out);
        }
        Some(s)
    }
    /// Where it feels the pointer, on the screen.
    fn feels(&self, name: &str) -> Vec<(i32, i32, i32, i32)> {
        let w = self.window(name).unwrap();
        let g = self.c.get_geometry(w).unwrap().reply().unwrap();
        let r = self.c.shape_get_rectangles(w, SK::INPUT).unwrap().reply().unwrap();
        r.rectangles.iter().map(|r| (r.x as i32 + g.x as i32, r.y as i32 + g.y as i32, r.width as i32, r.height as i32)).collect()
    }
    /// Told to the window, so the person's own pointer stays where it is.
    fn send(&self, name: &str, press: bool, x: i32, y: i32) {
        let w = self.window(name).unwrap();
        let e = ButtonPressEvent { response_type: if press { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT }, detail: 1, sequence: 0, time: 0, root: self.root, event: w, child: 0, root_x: x as i16, root_y: y as i16, event_x: 0, event_y: 0, state: KeyButMask::default(), same_screen: true };
        self.c.send_event(false, w, EventMask::NO_EVENT, e).unwrap();
        self.c.flush().unwrap();
    }
    fn click(&self, name: &str, x: i32, y: i32) {
        self.send(name, true, x, y);
        self.send(name, false, x, y);
    }
}

const NOTCH_WINDOW: &str = "claude-nonstop notch";
const PANEL: &str = "claude-nonstop panel";

#[test]
fn stands_at_the_edge_and_opens_when_it_is_clicked() {
    // Without this, X11 on a Wayland desktop shows only the thin line.
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    std::env::remove_var("WAYLAND_DISPLAY");
    let x = Server::new();
    let g = Gateway::start(&snapshot("working", ""));
    let n = Notch::start(Some(&g));
    wait("the closed notch", || x.look(NOTCH_WINDOW).is_some_and(|s| s.at.2 == 120 && s.alpha(60, 30) == 255));
    let s = x.look(NOTCH_WINDOW).unwrap();
    let left = (x.size.0 - 72) / 2;
    assert_eq!(s.at, (left - 24, -24, 120, 76), "with its light around it");
    // Black, but for a trace of the icon's light.
    let inside = s.px[(30 * 120 + 33) as usize];
    assert!(inside >> 24 == 255 && [16, 8, 0].iter().all(|c| inside >> c & 0xFF <= 12), "black inside: {inside:08X}");
    assert!(s.alpha(2, 74) < 60, "and clear outside");
    assert_eq!(x.feels(NOTCH_WINDOW), [(left, 0, 72, 28)], "it feels the pointer only where it can be seen");
    let first = s.px.clone();
    wait("the bars to move", || x.look(NOTCH_WINDOW).is_some_and(|s| s.px != first));

    g.send(&snapshot("working", r#","edge":"left","numbers":true"#));
    wait("the left edge", || x.look(NOTCH_WINDOW).is_some_and(|s| s.at.0 == -24 && (s.at.2, s.at.3) == (34 + 48, 94 + 48)));
    g.send(&snapshot("idle", r#","size":"thin""#));
    wait("the thin line", || x.look(NOTCH_WINDOW).is_some_and(|s| (s.at.2, s.at.3) == (56 + 48, 8 + 48)));

    g.send(&snapshot("idle", ""));
    wait("the closed notch again", || x.feels(NOTCH_WINDOW) == [(left, 0, 72, 28)]);
    x.click(NOTCH_WINDOW, left + 30, 10);
    wait("the panel", || x.look(PANEL).is_some_and(|s| s.alpha(64 + 20, 64 + 400) == 255));
    std::thread::sleep(std::time::Duration::from_millis(700));
    let p = x.look(PANEL).unwrap();
    assert_eq!((p.at.2, p.at.3), (372 + 128, 440 + 128));
    let corner = (p.at.0 + 64, p.at.1 + 64);
    assert_eq!(corner, ((x.size.0 - 372) / 2, 0));
    assert_eq!(x.feels(PANEL), [(corner.0 - 6, corner.1 - 6, 372 + 12, 440 + 12)]);
    // "Switch for me", at the bottom left.
    x.click(PANEL, corner.0 + 40, corner.1 + 415);
    wait("the switch to be used", || g.asked.lock().unwrap().iter().any(|a| a.starts_with("PUT /api/pin")));
    // The gateway stops: it stays, in grey, and says so in the panel.
    g.stop();
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(x.look(PANEL).is_some());
    drop(n);
}

#[test]
fn another_copy_gives_way_and_the_open_command_opens_the_panel() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    std::env::remove_var("WAYLAND_DISPLAY");
    let x = Server::new();
    let g = Gateway::start(&snapshot("idle", ""));
    let mut n = Notch::start(Some(&g));
    wait("the closed notch", || x.window(NOTCH_WINDOW).is_some());
    let run = |arg: &str| std::process::Command::new(NOTCH).arg(arg).env("CLAUDE_NONSTOP_HOME", &n.home).status().unwrap();
    assert!(run("--open").success());
    wait("the panel", || x.window(PANEL).is_some());
    assert!(run("--open").success());
    wait("the panel to close", || x.window(PANEL).is_none());
    assert!(run("--quit").success());
    wait("it to end", || n.child.try_wait().unwrap().is_some());
}
