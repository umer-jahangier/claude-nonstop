//! Where the notch stands, and what it shows in each situation. Only rules here, no windows, so
//! they can be tested one by one.

use crate::draw;
use crate::model::{Edge, NotchSettings, Over};

/// A rectangle on the screen, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Area {
        Area { x, y, w, h }
    }
    pub fn touches(&self, o: &Area) -> bool {
        self.x < o.x + o.w && self.x + self.w > o.x && self.y < o.y + o.h && self.y + self.h > o.y
    }
    pub fn covers(&self, o: &Area) -> bool {
        self.x <= o.x && self.y <= o.y && self.x + self.w >= o.x + o.w && self.y + self.h >= o.y + o.h
    }
    pub fn holds(&self, x: f32, y: f32, margin: f32) -> bool {
        x >= self.x - margin && x <= self.x + self.w + margin && y >= self.y - margin && y <= self.y + self.h + margin
    }
}

/// The open panel's size, in units.
pub const PANEL: (f32, f32) = (crate::panel::W, crate::panel::H);

/// Where something of this size stands on its edge: `at` (0 to 1) is where the closed notch's
/// middle lies along it. Larger things keep to that middle as far as the screen allows.
pub fn spot(screen: Area, edge: Edge, at: f32, closed: (f32, f32), size: (f32, f32)) -> Area {
    let along = |from: f32, long: f32, closed: f32, size: f32| {
        let keep = |v: f32, size: f32| v.clamp(from + size / 2.0, (from + long - size / 2.0).max(from + size / 2.0));
        (keep(keep(from + at * long, closed), size) - size / 2.0).round()
    };
    let (w, h) = size;
    let (x, y) = match edge {
        Edge::Top => (along(screen.x, screen.w, closed.0, w), screen.y),
        Edge::Bottom => (along(screen.x, screen.w, closed.0, w), screen.y + screen.h - h),
        Edge::Left => (screen.x, along(screen.y, screen.h, closed.1, h)),
        Edge::Right => (screen.x + screen.w - w, along(screen.y, screen.h, closed.1, h)),
    };
    Area { x, y, w, h }
}

/// The edge a point is nearest to, and how far along it (0 to 1): where a dragged notch lands.
pub fn nearest(screen: Area, x: f32, y: f32) -> (Edge, f32) {
    let away = [(Edge::Top, y - screen.y), (Edge::Bottom, screen.y + screen.h - y), (Edge::Left, x - screen.x), (Edge::Right, screen.x + screen.w - x)];
    let edge = away.iter().fold(away[0], |a, b| if b.1 < a.1 { *b } else { a }).0;
    let at = if edge.side() { (y - screen.y) / screen.h } else { (x - screen.x) / screen.w };
    (edge, at.clamp(0.0, 1.0))
}

/// Everything that decides what's shown.
#[derive(Clone, Copy, Debug, Default)]
pub struct Situation {
    pub open: bool,
    pub dragging: bool,
    /// Something is full screen on this screen.
    pub full_screen: bool,
    /// The screen is locked or off.
    pub away: bool,
    /// A window lies under the notch.
    pub covered: bool,
    /// It dropped down because Claude needs the person, or every line is out.
    pub dropped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Nothing,
    Thin,
    Icons,
    Open,
}

pub fn shown(s: &Situation, set: &NotchSettings, now: i64) -> Shown {
    if s.away || (s.full_screen && !s.dragging) {
        return Shown::Nothing;
    }
    // Opened by the keyboard it's shown even while the notch itself is switched off or hidden.
    if s.open && !s.dragging {
        return Shown::Open;
    }
    if !set.on || set.hidden_until.is_some_and(|t| t > now) {
        return Shown::Nothing;
    }
    let covered = s.covered && set.over != Over::Stay && !s.dragging && !s.dropped;
    if covered && set.over == Over::Hide {
        return Shown::Nothing;
    }
    if set.thin || covered {
        return Shown::Thin;
    }
    Shown::Icons
}

/// Whether a press on it belongs to the window beneath: only on the thin line over an app.
pub fn lets_clicks_through(s: &Situation, set: &NotchSettings, shown: Shown) -> bool {
    shown == Shown::Thin && s.covered && set.over == Over::Shrink
}

/// Whether the icon moves.
pub fn moving(shown: Shown, still_wanted: bool) -> bool {
    matches!(shown, Shown::Icons | Shown::Open) && !still_wanted
}

/// The closed notch's size in pixels.
pub fn closed_px(set: &NotchSettings, thin: bool, scale: f32) -> (f32, f32) {
    let (w, h) = draw::closed_size(set.edge, thin, set.numbers && !thin);
    ((w * scale).round(), (h * scale).round())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { x: 0.0, y: 0.0, w: 1920.0, h: 1032.0 };

    #[test]
    fn stands_on_each_edge_and_never_leaves_the_screen() {
        assert_eq!(spot(SCREEN, Edge::Top, 0.5, (72.0, 28.0), (72.0, 28.0)), Area::new(924.0, 0.0, 72.0, 28.0));
        assert_eq!(spot(SCREEN, Edge::Bottom, 0.5, (72.0, 28.0), (72.0, 28.0)), Area::new(924.0, 1004.0, 72.0, 28.0));
        assert_eq!(spot(SCREEN, Edge::Left, 0.5, (28.0, 72.0), (28.0, 72.0)), Area::new(0.0, 480.0, 28.0, 72.0));
        assert_eq!(spot(SCREEN, Edge::Right, 0.0, (28.0, 72.0), (28.0, 72.0)), Area::new(1892.0, 0.0, 28.0, 72.0));
        // The panel opens around the notch's middle, as far as the corner allows.
        assert_eq!(spot(SCREEN, Edge::Top, 0.0, (72.0, 28.0), PANEL).x, 0.0);
        assert_eq!(spot(SCREEN, Edge::Top, 0.25, (72.0, 28.0), PANEL).x, 294.0);
        assert_eq!(spot(SCREEN, Edge::Right, 1.0, (28.0, 72.0), PANEL).y, 592.0);
        // A second screen, left of the first one.
        let left = Area { x: -1280.0, y: 100.0, w: 1280.0, h: 700.0 };
        assert_eq!(spot(left, Edge::Top, 0.5, (72.0, 28.0), (72.0, 28.0)), Area::new(-676.0, 100.0, 72.0, 28.0));
    }

    #[test]
    fn a_dragged_notch_lands_on_the_nearest_edge_and_keeps_its_place_along_it() {
        assert_eq!(nearest(SCREEN, 480.0, 90.0), (Edge::Top, 0.25));
        assert_eq!(nearest(SCREEN, 1900.0, 516.0), (Edge::Right, 0.5));
        assert_eq!(nearest(SCREEN, 30.0, 700.0).0, Edge::Left);
        assert_eq!(nearest(SCREEN, 960.0, 1000.0).0, Edge::Bottom);
    }

    #[test]
    fn stays_out_of_the_way() {
        let set = NotchSettings::default();
        let s = Situation::default();
        let what = |s: Situation, set: &NotchSettings| shown(&s, set, 1000);
        assert_eq!(what(s, &set), Shown::Icons);
        let over = Situation { covered: true, ..s };
        assert_eq!(what(over, &set), Shown::Thin);
        assert_eq!(what(over, &NotchSettings { over: Over::Hide, ..set.clone() }), Shown::Nothing);
        assert_eq!(what(over, &NotchSettings { over: Over::Stay, ..set.clone() }), Shown::Icons);
        assert_eq!(what(Situation { dropped: true, ..over }, &set), Shown::Icons, "drops down when Claude needs you");
        assert_eq!(what(Situation { dropped: true, ..over }, &NotchSettings { over: Over::Hide, ..set.clone() }), Shown::Icons);
        assert_eq!(what(Situation { full_screen: true, dropped: true, open: true, ..over }, &set), Shown::Nothing, "never over full screen");
        assert_eq!(what(Situation { away: true, open: true, ..s }, &set), Shown::Nothing);
        assert_eq!(what(Situation { open: true, ..over }, &set), Shown::Open);
        assert_eq!(what(s, &NotchSettings { on: false, ..set.clone() }), Shown::Nothing);
        assert_eq!(what(s, &NotchSettings { hidden_until: Some(2000), ..set.clone() }), Shown::Nothing);
        assert_eq!(what(s, &NotchSettings { hidden_until: Some(500), ..set.clone() }), Shown::Icons);
        assert_eq!(what(Situation { dragging: true, ..over }, &set), Shown::Icons, "full size while it's dragged");
        assert!(lets_clicks_through(&over, &set, Shown::Thin));
        assert!(!lets_clicks_through(&s, &NotchSettings { thin: true, ..set.clone() }, Shown::Thin), "nothing beneath to click");
    }
}
