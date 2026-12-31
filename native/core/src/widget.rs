//! The taskbar widget: its three looks, the tray icon, and where on the taskbar there's room.

use crate::draw::{self, Ring, NUMBER, WHITE};
use crate::model::{Clock, Look, Snapshot, State, Status, WidgetSettings};
use crate::panel::shown_lines;
use crate::raster::{Bitmap, Canvas, Color, Path};
use crate::text::{self, Align};

pub const H: f32 = 40.0;
/// Room around it for its light.
pub const HALO: f32 = 24.0;
/// How much of the taskbar stays free on each side of it.
pub const MARGIN: f32 = 8.0;

/// Everything the widget shows. While this stays the same, nothing is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub look: Look,
    pub state: State,
    /// In whole percent.
    pub left: (i32, i32),
    /// The lines that aren't in use, for "All accounts": their ring, and what's left.
    others: Vec<(Ring, i32)>,
    pub number: Option<String>,
    /// A dark plate under it: on a light taskbar, white rings and letters can't be seen.
    pub plate: bool,
}

impl View {
    pub fn of(s: &Snapshot, connected: bool, set: &WidgetSettings, light: bool, clock: &dyn Clock) -> View {
        let state = if connected { s.state } else { State::Offline };
        let (a, b) = s.left();
        let others = if set.look == Look::All {
            shown_lines(s)
                .into_iter()
                .filter(|l| s.line.as_deref() != Some(&l.id))
                .map(|l| {
                    let (session, week) = l.left();
                    let ring = match l.status {
                        Status::SignIn | Status::Off => Ring::Gone,
                        Status::Out => Ring::Limit,
                        _ => Ring::Ready,
                    };
                    (ring, session.min(week).round() as i32)
                })
                .collect()
        } else {
            Vec::new()
        };
        // One ring shows what runs out first, and so does its number.
        let known = s.current().is_some_and(|l| !l.key && l.session.is_some());
        let number = || if set.look == Look::One && known && s.state != State::Limit { format!("{}%", a.min(b).round()) } else { s.number(clock) };
        View { look: set.look, state, left: (a.round() as i32, b.round() as i32), others, number: set.numbers.then(number), plate: light }
    }

    /// How wide it is. "All accounts" has a ring for each, so it's narrower with fewer.
    pub fn width(&self) -> f32 {
        let w = match self.look {
            Look::Duo => 66.0,
            Look::All => 14.0 + 24.0 + 21.0 * self.others.len() as f32,
            Look::One => 42.0,
        };
        w + if self.number.is_some() { 38.0 } else { 0.0 }
    }

    /// Where its parts start: the first ring or icon, the ring of the line in use, the number.
    fn places(&self) -> (f32, f32, f32) {
        let (inside, gap) = match self.look {
            Look::Duo => (17.0 + 10.0 + 22.0, 10.0),
            Look::All => (24.0 + 21.0 * self.others.len() as f32, 6.0),
            Look::One => (34.0, 9.0),
        };
        let text = self.number.as_ref().map_or(0.0, |n| gap + text::width(n, NUMBER));
        let x = (self.width() - inside - text) / 2.0;
        (x, if self.look == Look::Duo { x + 27.0 } else { x }, x + inside + gap)
    }

    /// The icon that moves: its corner and size. "All accounts" has none.
    pub fn icon(&self) -> Option<(f32, f32, f32)> {
        let (x, _, _) = self.places();
        match self.look {
            Look::Duo => Some((x, H / 2.0 - 8.5, 17.0)),
            Look::One => Some((x + 10.0, H / 2.0 - 7.0, 14.0)),
            Look::All => None,
        }
    }

    /// Everything that stands still. Its corner is HALO above and left of the widget's own.
    pub fn picture(&self, scale: f32) -> Bitmap {
        let w = self.width();
        let mut c = Canvas::new(w + 2.0 * HALO, H + 2.0 * HALO, scale, -HALO, -HALO);
        if self.plate {
            let mut p = Path::new();
            p.round_rect(0.0, 0.0, w, H, 9.0);
            c.fill(&p, Color::hex(0x17110E));
        }
        let (_, x, n) = self.places();
        let (session, week) = (self.left.0 as f32, self.left.1 as f32);
        match self.look {
            Look::Duo => draw::ring(&mut c, x, H / 2.0 - 11.0, 22.0, Ring::Now(self.state), session, Some(week)),
            Look::One => draw::ring(&mut c, x, H / 2.0 - 17.0, 34.0, Ring::Now(self.state), session.min(week), None),
            Look::All => {
                draw::ring(&mut c, x, H / 2.0 - 12.0, 24.0, Ring::Now(self.state), session, Some(week));
                for (i, (ring, left)) in self.others.iter().enumerate() {
                    draw::ring(&mut c, x + 30.0 + 21.0 * i as f32, H / 2.0 - 7.5, 15.0, *ring, *left as f32, None);
                }
            }
        }
        if let Some(text) = &self.number {
            text::draw(&mut c, text, NUMBER, WHITE, n, H / 2.0 - 6.0, 12.0, Align::Left);
        }
        c.finish()
    }

    /// The light under the pointer.
    pub fn hover(&self, scale: f32) -> Bitmap {
        let mut c = Canvas::new(self.width(), H, scale, 0.0, 0.0);
        let mut p = Path::new();
        p.round_rect(0.0, 0.0, self.width(), H, 9.0);
        c.fill(&p, WHITE.alpha(0.1));
        c.finish()
    }
}

/// The one ring with its icon as a small square picture, for a notification area or a menu bar.
pub fn tray(state: State, left: f32, plate: bool, px: usize) -> Bitmap {
    let mut c = Canvas::new(16.0, 16.0, px as f32 / 16.0, 0.0, 0.0);
    if plate {
        let mut p = Path::new();
        p.circle(8.0, 8.0, 8.0);
        c.fill(&p, Color::hex(0x17110E));
    }
    // Inside its plate, so a white ring still ends somewhere.
    let (at, size) = if plate { (1.5, 13.0) } else { (0.0, 16.0) };
    draw::ring(&mut c, at, at, size, Ring::Now(state), left, None);
    draw::icon(&mut c, state, 8.0 - size * 0.225, 8.0 - size * 0.225, size * 0.45, None);
    c.finish()
}

/// What the tray icon says when the pointer rests on it, and what a screen reader reads.
pub fn words(s: &Snapshot, connected: bool, clock: &dyn Clock) -> String {
    if !connected {
        return "claude-nonstop isn't running".into();
    }
    if let Some(text) = &s.connection {
        return format!("claude-nonstop: {text}");
    }
    let Some(l) = s.current() else { return "claude-nonstop".into() };
    match s.state {
        State::Limit => format!("claude-nonstop: every line is out. Back at {}", s.number(clock)),
        _ if l.key => format!("claude-nonstop: {}. {}, pay as you go", s.state.word(), l.name),
        _ => format!("claude-nonstop: {}. {}, {}% of the session left", s.state.word(), l.name, s.left().0.round()),
    }
}

/// Where something `width` wide fits on the taskbar: right against the notification area, or as
/// far left as there's room. Everything is in pixels along the bar. `taken` is what's on the bar
/// already, in any order; `end` is where the notification area starts.
pub fn room(bar: (f32, f32), end: f32, taken: &[(f32, f32)], width: f32, margin: f32, left: bool) -> Option<f32> {
    let mut busy: Vec<(f32, f32)> = taken.iter().copied().filter(|t| t.1 > bar.0 && t.0 < end).collect();
    busy.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The gaps between them, from left to right.
    let mut gaps = Vec::new();
    let mut from = bar.0;
    for (a, b) in busy {
        gaps.push((from, a));
        from = from.max(b);
    }
    gaps.push((from, end));
    let fits = |g: &&(f32, f32)| g.1 - g.0 >= width + 2.0 * margin;
    if left {
        gaps.iter().find(fits).map(|g| g.0 + margin)
    } else {
        // Only right beside the notification area: anywhere else it would jump about.
        gaps.last().filter(fits).map(|g| g.1 - margin - width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{example, Still, STATES};

    const NOW: i64 = 1_798_555_020_000;
    fn view(state: State, look: Look, numbers: bool) -> View {
        View::of(&example(state, NOW), true, &WidgetSettings { look, numbers, ..Default::default() }, false, &Still(NOW))
    }

    #[test]
    fn has_the_design_sizes() {
        for state in STATES {
            for (look, w) in [(Look::Duo, 66.0), (Look::All, 122.0), (Look::One, 42.0)] {
                assert_eq!(view(state, look, false).width(), w);
                let with = view(state, look, true);
                assert_eq!(with.width(), w + 38.0);
                // The number ends inside it.
                let (first, _, n) = with.places();
                let end = n + text::width(with.number.as_ref().unwrap(), NUMBER);
                assert!(first >= 2.0 && end <= with.width() - 2.0, "{state:?} {look:?}: {first} to {end} in {}", with.width());
            }
        }
    }

    #[test]
    fn shows_no_more_than_five_and_every_kind_as_it_is() {
        let v = view(State::Working, Look::All, false);
        assert_eq!(v.others.iter().map(|o| o.0).collect::<Vec<_>>(), [Ring::Limit, Ring::Ready, Ring::Gone, Ring::Ready]);
        let mut s = example(State::Working, NOW);
        let one = s.lines[2].clone();
        for i in 0..6 {
            s.lines.push(crate::model::Line { id: format!("x{i}"), ..one.clone() });
        }
        let set = WidgetSettings { look: Look::All, ..Default::default() };
        assert_eq!(View::of(&s, true, &set, false, &Still(NOW)).others.len(), 4);
        s.lines.truncate(1);
        assert_eq!(View::of(&s, true, &set, false, &Still(NOW)).width(), 38.0);
        let mut low = example(State::Working, NOW);
        low.lines[0].week = Some(12.0);
        assert_eq!(View::of(&low, true, &WidgetSettings { look: Look::One, numbers: true, ..Default::default() }, false, &Still(NOW)).number.as_deref(), Some("12%"));
        // Without the gateway it's grey, whatever was known last.
        assert_eq!(View::of(&s, false, &set, false, &Still(NOW)).state, State::Offline);
    }

    #[test]
    fn finds_room_on_the_taskbar() {
        let bar = (0.0, 1920.0);
        // Centred, as measured on Windows 11: start, search and six apps.
        let centred: Vec<(f32, f32)> = std::iter::once((784.0, 829.0)).chain((0..7).map(|i| (829.0 + 44.0 * i as f32, 873.0 + 44.0 * i as f32))).collect();
        assert_eq!(room(bar, 1662.0, &centred, 66.0, 8.0, false), Some(1588.0));
        assert_eq!(room(bar, 1662.0, &centred, 66.0, 8.0, true), Some(8.0));
        // With the weather at the far left, it stands beside it.
        let weather = [centred.clone(), vec![(0.0, 160.0)]].concat();
        assert_eq!(room(bar, 1662.0, &weather, 66.0, 8.0, true), Some(168.0));
        // Left-aligned: left means after the buttons.
        let left: Vec<(f32, f32)> = centred.iter().map(|b| (b.0 - 784.0, b.1 - 784.0)).collect();
        assert_eq!(room(bar, 1662.0, &left, 66.0, 8.0, true), Some(361.0));
        assert_eq!(room(bar, 1662.0, &left, 66.0, 8.0, false), Some(1588.0));
        // Full of apps: no room on the right, none anywhere.
        let full: Vec<(f32, f32)> = (0..38).map(|i| (44.0 * i as f32, 44.0 + 44.0 * i as f32)).collect();
        assert_eq!(room(bar, 1662.0, &full, 66.0, 8.0, false), None);
        assert_eq!(room(bar, 1662.0, &full, 66.0, 8.0, true), None);
        // Exactly enough is enough.
        assert_eq!(room((0.0, 182.0), 182.0, &[(0.0, 100.0)], 66.0, 8.0, false), Some(108.0));
        assert_eq!(room((0.0, 182.0), 182.0, &[(0.0, 101.0)], 66.0, 8.0, false), None);
    }

    #[test]
    fn says_what_it_shows() {
        let say = |s| words(&example(s, NOW), true, &Still(NOW));
        assert_eq!(say(State::Working), "claude-nonstop: Working. Main account, 81% of the session left");
        assert!(say(State::Limit).starts_with("claude-nonstop: every line is out. Back at "));
        assert_eq!(words(&example(State::Idle, NOW), false, &Still(NOW)), "claude-nonstop isn't running");
    }
}
