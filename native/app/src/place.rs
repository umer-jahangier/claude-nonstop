//! Where the window stood when it was closed, so it opens there again.

use notch_core::json::Json;
use std::path::PathBuf;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder};

/// In pixels of the whole desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    at: Option<(i32, i32)>,
    size: Option<(u32, u32)>,
    maximized: bool,
}

fn file() -> PathBuf {
    gate::home().join("app-window.json")
}

pub fn load() -> Place {
    std::fs::read_to_string(file()).ok().and_then(|t| read(&t)).unwrap_or_default()
}

fn read(text: &str) -> Option<Place> {
    let j = Json::parse(text)?;
    let n = |k: &str| j.get(k).number().filter(|v| v.abs() < 100_000.0);
    Some(Place { at: n("x").zip(n("y")).map(|(x, y)| (x as i32, y as i32)), size: n("w").zip(n("h")).filter(|(w, h)| *w >= 300.0 && *h >= 200.0).map(|(w, h)| (w as u32, h as u32)), maximized: j.get("max").is() })
}

pub fn save(window: &Window) {
    let old = load();
    // While it fills the screen, the place it goes back to is the one kept before.
    let place = if window.is_maximized() || window.is_minimized() {
        Place { maximized: window.is_maximized(), ..old }
    } else {
        let (p, s) = (window.outer_position().unwrap_or_default(), window.inner_size());
        Place { at: Some((p.x, p.y)), size: Some((s.width, s.height)), maximized: false }
    };
    let ((x, y), (w, h)) = (place.at.unwrap_or_default(), place.size.unwrap_or_default());
    let _ = std::fs::write(file(), format!("{{\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"max\":{}}}", place.maximized));
}

/// Whether enough of it to grab lies on one of these screens (x, y, width, height).
fn reachable(at: (i32, i32), size: (u32, u32), screens: &[(i32, i32, u32, u32)]) -> bool {
    screens.iter().any(|s| {
        let over = |a: i32, long: u32, b: i32, wide: u32| (a + long as i32).min(b + wide as i32) - a.max(b);
        over(at.0, size.0, s.0, s.2) >= 120 && at.1 >= s.1 - 8 && at.1 < s.1 + s.3 as i32 - 40
    })
}

impl Place {
    pub fn on<T>(&self, b: WindowBuilder, events: &EventLoopWindowTarget<T>) -> WindowBuilder {
        let screens: Vec<_> = events.available_monitors().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height)).collect();
        let main = events.primary_monitor();
        let (free, scale) = main.as_ref().map_or(((1360, 860), 1.0), |m| ((m.size().width, m.size().height), m.scale_factor()));
        // The design's size, or as much of it as the screen has room for.
        let fits = |v: f64, room: u32| v.min(room as f64 / scale - 80.0).max(520.0);
        let first = LogicalSize::new(fits(1240.0, free.0), fits(796.0, free.1));
        let b = match self.size {
            Some((w, h)) => b.with_inner_size(PhysicalSize::new(w, h)),
            None => b.with_inner_size(first),
        };
        let b = match (self.at, self.size) {
            (Some(at), Some(size)) if reachable(at, size, &screens) => b.with_position(PhysicalPosition::new(at.0, at.1)),
            // In the middle, a little above it.
            _ => match &main {
                Some(m) => {
                    let s = self.size.map_or((first.width * scale, first.height * scale), |(w, h)| (w as f64, h as f64));
                    b.with_position(PhysicalPosition::new(m.position().x + ((free.0 as f64 - s.0) / 2.0) as i32, m.position().y + ((free.1 as f64 - s.1) / 2.4).max(0.0) as i32))
                }
                None => b,
            },
        };
        b.with_maximized(self.maximized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_forgives() {
        assert_eq!(read(r#"{"x":-20,"y":30,"w":1240,"h":796,"max":true}"#), Some(Place { at: Some((-20, 30)), size: Some((1240, 796)), maximized: true }));
        assert_eq!(read(r#"{"x":1,"y":1,"w":1,"h":1}"#).unwrap().size, None);
        assert_eq!(read("broken"), None);
    }

    #[test]
    fn never_opens_where_nobody_can_reach_it() {
        let screens = [(0, 0, 1920, 1080), (-1280, 100, 1280, 720)];
        assert!(reachable((300, 100), (1240, 796), &screens) && reachable((-1200, 120), (900, 600), &screens));
        // The second screen was taken away, or the window hung below or above.
        assert!(!reachable((2100, 100), (1240, 796), &screens) && !reachable((300, 1070), (1240, 796), &screens) && !reachable((300, -300), (1240, 796), &screens));
    }
}
