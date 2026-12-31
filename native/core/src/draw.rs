//! The closed notch, the thin line, the rings and the icons.

use crate::model::{Edge, State};
use crate::motion::Loop;
use crate::raster::{Bitmap, Canvas, Color, Path, Turn};
use crate::text::{self, style, Align, Style};

pub const WHITE: Color = Color::hex(0xFFFFFF);
/// Second-level text, on black.
pub const SOFT: Color = Color::hex(0xCFC7C0);
/// The small numbers next to a ring.
pub const NUMBER: Style = style(12.0, 680.0, 88.0);

/// The notch's outline for any size and edge, from the design (code/notch-shape.js): `l` along
/// the edge, `t` away from it, corners flaring into the edge by `e` and rounded by `r` inside.
pub fn notch_path(l: f32, t: f32, e: f32, r: f32, edge: Edge) -> Path {
    let r = r.min((t - e).max(0.0));
    let mut p = Path::new();
    p.move_to(0.0, 0.0);
    p.arc_to(e, e, false, true, e, e);
    p.line_to(e, t - r);
    p.arc_to(r, r, false, false, e + r, t);
    p.line_to(l - e - r, t);
    p.arc_to(r, r, false, false, l - e, t - r);
    p.line_to(l - e, e);
    p.arc_to(e, e, false, true, l, 0.0);
    let turn = match edge {
        Edge::Top => Turn::NONE,
        Edge::Bottom => Turn { d: -1.0, f: t, ..Turn::NONE },
        Edge::Left => Turn { a: 0.0, b: 1.0, c: 1.0, d: 0.0, e: 0.0, f: 0.0 },
        Edge::Right => Turn { a: 0.0, b: 1.0, c: -1.0, d: 0.0, e: t, f: 0.0 },
    };
    p.turned(turn)
}

/// The two corners where the notch flares into the edge, by themselves: `first` is the one at the
/// start of the edge (left or top). For a platform that moves the shape's parts.
pub fn flare(edge: Edge, first: bool, scale: f32) -> Bitmap {
    let mut p = Path::new();
    p.move_to(0.0, 0.0);
    p.arc_to(6.0, 6.0, false, true, 6.0, 6.0);
    p.line_to(6.0, 0.0);
    let flip = if first { Turn::NONE } else { Turn { a: -1.0, e: 6.0, ..Turn::NONE } };
    let turn = match edge {
        Edge::Top => Turn::NONE,
        Edge::Bottom => Turn { d: -1.0, f: 6.0, ..Turn::NONE },
        Edge::Left => Turn { a: 0.0, b: 1.0, c: 1.0, d: 0.0, e: 0.0, f: 0.0 },
        Edge::Right => Turn { a: 0.0, b: 1.0, c: -1.0, d: 0.0, e: 6.0, f: 0.0 },
    };
    let mut c = Canvas::new(6.0, 6.0, scale, 0.0, 0.0);
    c.fill(&p.turned(flip).turned(turn), Color::hex(0));
    c.finish()
}

/// One plain colour, to be shown as large as needed.
pub fn plain(color: Color) -> Bitmap {
    let mut c = Canvas::new(8.0, 8.0, 1.0, 0.0, 0.0);
    let mut p = Path::new();
    p.round_rect(0.0, 0.0, 8.0, 8.0, 0.0);
    c.fill(&p, color);
    c.finish()
}

// ------------------------------------------------------------------ rings

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ring {
    /// The line in use, in the state's colour.
    Now(State),
    /// Another line that can take over.
    Ready,
    Limit,
    /// Signed out, or switched off.
    Gone,
}

/// The rings of a line in a `size` square at (x, y): the session, and inside it the week.
pub fn ring(c: &mut Canvas, x: f32, y: f32, size: f32, kind: Ring, session: f32, week: Option<f32>) {
    let k = size / 48.0;
    let place = Turn::scale(k).then(Turn::at(x, y));
    let small = size < 40.0;
    let two = week.is_some();
    let kind = if kind == Ring::Now(State::Limit) { Ring::Limit } else { kind };
    let w1 = if two { if small { 6.6 } else { 6.0 } } else if size < 24.0 { 7.0 } else { 5.4 };
    let (r2, w2) = if small { (11.9, 5.4) } else { (13.4, 4.0) };
    let circle = |r: f32, w: f32| {
        let mut p = Path::new();
        p.ring(24.0, 24.0, r, w, 0.0, 1.0, false);
        p.turned(place)
    };
    // The track.
    let track = if kind == Ring::Limit { Color::hex(0xFF4639).alpha(if two { 0.4 } else { 0.66 }) } else { WHITE.alpha(0.17) };
    if kind == Ring::Gone {
        let mut p = Path::new();
        // From the right, like SVG draws a circle, 5 on and 5 off of 100.
        for i in 0..10 {
            p.ring(24.0, 24.0, 20.5, w1, 0.25 + i as f32 * 0.1, 0.05, false);
        }
        c.fill(&p.turned(place), track);
        return;
    }
    c.fill(&circle(20.5, w1), track);
    if two {
        c.fill(&circle(r2, w2), track);
    }
    if kind == Ring::Limit {
        return;
    }
    let (outer, inner) = match kind {
        Ring::Now(s) => s.rings(),
        _ => (Color::hex(0xF2ECE6), Color::hex(0xA8A29A)),
    };
    // Round ends reach half the width further, so the line itself is that much shorter.
    let part = |v: f32, r: f32, w: f32, cap: f32| {
        let mut p = Path::new();
        let length = if v >= 99.5 { 1.0 } else { ((v - cap).max(0.01)) / 100.0 };
        p.ring(24.0, 24.0, r, w, 0.0, length, true);
        p.turned(place)
    };
    let a = part(session, 20.5, w1, w1 / 2.0 / (std::f32::consts::TAU * 20.5) * 100.0);
    let b = week.map(|w| part(w, r2, w2, 2.2));
    let paint = |c: &mut Canvas| {
        c.fill(&a, outer);
        if let Some(b) = &b {
            c.fill(b, inner);
        }
    };
    let (g1, g2) = match kind {
        Ring::Ready => (0.3, 0.12),
        Ring::Now(State::Offline) => (0.0, 0.0),
        _ => (if two { if small { 0.5 } else { 0.62 } } else { 0.85 }, 0.5),
    };
    if g1 > 0.0 {
        c.blurred(size * 0.05 + 0.6, g1, paint);
        c.blurred(size * 0.16 + 1.0, g2, paint);
    }
    paint(c);
}

// ------------------------------------------------------------------ icons

/// A piece of an icon that moves by itself, in the icon's 24-unit box.
struct Part {
    path: Path,
    alpha: f32,
    moves: Option<Loop>,
    /// What it turns or stretches around.
    centre: (f32, f32),
}

fn parts(state: State) -> Vec<Vec<Part>> {
    let dot = |x: f32, y: f32, r: f32, alpha: f32| {
        let mut path = Path::new();
        path.circle(x, y, r);
        Part { path, alpha, moves: Some(Loop::Turn { seconds: 1.5 }), centre: (12.0, 12.0) }
    };
    let still = |path: Path| vec![vec![Part { path, alpha: 1.0, moves: None, centre: (12.0, 12.0) }]];
    match state {
        // The three dots turn together, so they are one group.
        State::Thinking => vec![vec![dot(12.0, 5.2, 4.0, 1.0), dot(17.9, 15.4, 3.2, 0.78), dot(6.1, 15.4, 2.5, 0.55)]],
        State::Offline => vec![vec![dot(12.0, 5.2, 4.0, 1.0), dot(17.9, 15.4, 3.2, 0.78), dot(6.1, 15.4, 2.5, 0.55)].into_iter().map(|p| Part { moves: None, ..p }).collect()],
        State::Working => [(2.6, 7.0, 10.0, 0.62, 0.0), (7.733, 2.5, 19.0, 0.78, 0.3), (12.867, 5.0, 14.0, 0.54, 0.15), (18.0, 8.5, 7.0, 0.70, 0.42)]
            .iter()
            .map(|&(x, y, h, seconds, ahead)| {
                let mut path = Path::new();
                path.round_rect(x, y, 3.4, h, 1.7);
                vec![Part { path, alpha: 1.0, moves: Some(Loop::Swing { low: 0.42, seconds, ahead }), centre: (x + 1.7, y + h / 2.0) }]
            })
            .collect(),
        State::Needs => {
            let mut path = Path::new();
            path.round_rect(9.9, 2.2, 4.2, 12.6, 2.1);
            path.circle(12.0, 19.4, 2.5);
            vec![vec![Part { path, alpha: 1.0, moves: Some(Loop::Swing { low: 0.45, seconds: 0.85, ahead: 0.0 }), centre: (12.0, 12.0) }]]
        }
        State::Limit => still(Path::svg("M12 2.200a9.800 9.800 0 1 0 .01 0zM7.600 10.300h8.800a1.700 1.700 0 0 1 0 3.400H7.600a1.700 1.700 0 0 1 0-3.400z")),
        State::Idle => still(Path::svg("M21.300 14.700A9.600 9.600 0 1 1 9.300 2.700a.7.7 0 0 1 .86.950 7.700 7.700 0 0 0 10.190 10.190.7.7 0 0 1 .950.860Z")),
    }
}

/// How a layer of an icon moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Still,
    Turn(Loop),
    /// Up and down, around its middle.
    Stretch(Loop),
    Fade(Loop),
}

/// A bitmap with its place, and how it moves by itself.
#[derive(Clone)]
pub struct Layer {
    pub bitmap: Bitmap,
    /// Its top left corner, and what it moves around, in units.
    pub x: f32,
    pub y: f32,
    pub cx: f32,
    pub cy: f32,
    pub motion: Motion,
}

fn paint_part(c: &mut Canvas, group: &[Part], state: State, size: f32, place: Turn, pose: &dyn Fn(&Part) -> (Turn, f32)) {
    let paint = |c: &mut Canvas, color: Color| {
        for p in group {
            let (turn, fade) = pose(p);
            c.fill(&p.path.turned(turn).turned(place), color.alpha(p.alpha * fade));
        }
    };
    if state != State::Offline {
        c.blurred(size * 0.12, 0.95, |c| paint(c, state.glow()));
        c.blurred(size * 0.34, 0.6, |c| paint(c, state.glow()));
    }
    paint(c, state.icon());
}

/// The icon as layers, each with its movement, for a compositor. `moving` false: all still.
pub fn icon_layers(state: State, x: f32, y: f32, size: f32, scale: f32, moving: bool) -> Vec<Layer> {
    let k = size / 24.0;
    let reach = (size * 0.34 * 3.0).ceil() + 1.0;
    parts(state)
        .iter()
        .map(|group| {
            let (l, t, r, b) = group.iter().filter_map(|p| p.path.bounds()).fold((24.0f32, 24.0f32, 0.0f32, 0.0f32), |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
            // A turning group needs room for every angle.
            let turning = matches!(group[0].moves, Some(Loop::Turn { .. }));
            let (l, t, r, b) = if turning { (0.0, 0.0, 24.0, 24.0) } else { (l, t, r, b) };
            // On whole pixels, so that still parts are as sharp as the rest.
            let snap = |v: f32| (v * scale).floor() / scale;
            let (left, top) = (snap(x + l * k - reach), snap(y + t * k - reach));
            let (w, h) = ((x + r * k + reach - left).ceil(), (y + b * k + reach - top).ceil());
            let mut c = Canvas::new(w, h, scale, left, top);
            paint_part(&mut c, group, state, size, Turn::scale(k).then(Turn::at(x, y)), &|_| (Turn::NONE, 1.0));
            let motion = match (moving, group[0].moves) {
                (true, Some(m @ Loop::Turn { .. })) => Motion::Turn(m),
                (true, Some(m)) if state == State::Needs => Motion::Fade(m),
                (true, Some(m)) => Motion::Stretch(m),
                _ => Motion::Still,
            };
            Layer { bitmap: c.finish(), x: left, y: top, cx: x + group[0].centre.0 * k, cy: y + group[0].centre.1 * k, motion }
        })
        .collect()
}

/// The icon at one moment of its movement (0 for how it stands still).
pub fn icon(c: &mut Canvas, state: State, x: f32, y: f32, size: f32, moment: Option<f32>) {
    let k = size / 24.0;
    for group in parts(state) {
        paint_part(c, &group, state, size, Turn::scale(k).then(Turn::at(x, y)), &|p| {
            let (Some(m), Some(t)) = (p.moves, moment) else { return (Turn::NONE, 1.0) };
            let (cx, cy) = p.centre;
            match m {
                Loop::Turn { .. } => {
                    let (s, co) = m.at(t).to_radians().sin_cos();
                    (Turn::at(-cx, -cy).then(Turn { a: co, b: s, c: -s, d: co, e: 0.0, f: 0.0 }).then(Turn::at(cx, cy)), 1.0)
                }
                Loop::Swing { .. } if state == State::Needs => (Turn::NONE, m.at(t)),
                Loop::Swing { .. } => (Turn::at(-cx, -cy).then(Turn { d: m.at(t), ..Turn::NONE }).then(Turn::at(cx, cy)), 1.0),
            }
        });
    }
}

// ------------------------------------------------------------------ the closed notch

/// Room around the notch for its light. A whole number of pixels at every usual scale.
pub const HALO: f32 = 24.0;

/// The size of the closed notch: along x and y.
pub fn closed_size(edge: Edge, thin: bool, numbers: bool) -> (f32, f32) {
    match (thin, edge.side()) {
        (true, true) => (8.0, 56.0),
        (true, false) => (56.0, 8.0),
        (false, true) => if numbers { (34.0, 94.0) } else { (28.0, 72.0) },
        (false, false) => (if numbers { 106.0 } else { 72.0 }, 28.0),
    }
}

/// Where the icon and the ring stand in the closed notch, and the number's middle.
pub fn closed_places(edge: Edge, number: Option<&str>) -> ((f32, f32), (f32, f32), (f32, f32)) {
    let (w, h) = closed_size(edge, false, number.is_some());
    if edge.side() {
        let total = 15.0 + 10.0 + 20.0 + if number.is_some() { 10.0 + 12.0 } else { 0.0 };
        let y = (h - total) / 2.0;
        ((w / 2.0 - 7.5, y), (w / 2.0 - 10.0, y + 25.0), (w / 2.0, y + 55.0))
    } else {
        let text = number.map_or(0.0, |n| 10.0 + text::width(n, NUMBER));
        let x = (w - (45.0 + text)) / 2.0;
        ((x, h / 2.0 - 7.5), (x + 25.0, h / 2.0 - 10.0), (x + 55.0, h / 2.0))
    }
}

/// The black shape with its light, the ring and the number: everything that stands still. Its
/// corner is HALO above and left of the notch's own.
pub fn closed(state: State, edge: Edge, left: (f32, f32), number: Option<&str>, scale: f32) -> Bitmap {
    let (w, h) = closed_size(edge, false, number.is_some());
    let (l, t) = if edge.side() { (h, w) } else { (w, h) };
    let mut c = Canvas::new(w + 2.0 * HALO, h + 2.0 * HALO, scale, -HALO, -HALO);
    let shape = notch_path(l, t, 6.0, 12.0, edge);
    c.blurred(7.0, 1.0, |c| c.fill(&shape, state.halo()));
    c.fill(&shape, Color::hex(0));
    let (_, r, n) = closed_places(edge, number);
    ring(&mut c, r.0, r.1, 20.0, Ring::Now(state), left.0, Some(left.1));
    if let Some(number) = number {
        let align = if edge.side() { Align::Middle } else { Align::Left };
        text::draw(&mut c, number, NUMBER, WHITE, n.0, n.1 - 6.0, 12.0, align);
    }
    c.finish()
}

/// The thin line over other windows. Its corner is HALO above and left, as well.
pub fn thin(state: State, edge: Edge, level: f32, scale: f32) -> Bitmap {
    let (w, h) = closed_size(edge, true, false);
    let thick = if state == State::Needs { 5.0 } else { 4.0 };
    let mut c = Canvas::new(w + 2.0 * HALO, h + 2.0 * HALO, scale, -HALO, -HALO);
    let (x, y, bw, bh) = match edge {
        Edge::Top => (0.0, 0.0, 56.0, thick),
        Edge::Bottom => (0.0, h - thick, 56.0, thick),
        Edge::Left => (0.0, 0.0, thick, 56.0),
        Edge::Right => (w - thick, 0.0, thick, 56.0),
    };
    let r = match edge {
        Edge::Top => [0.0, 0.0, 3.0, 3.0],
        Edge::Bottom => [3.0, 3.0, 0.0, 0.0],
        Edge::Left => [0.0, 3.0, 3.0, 0.0],
        Edge::Right => [3.0, 0.0, 0.0, 3.0],
    };
    let mut ground = Path::new();
    ground.round_rect4(x, y, bw, bh, r);
    c.fill(&ground, Color::hex(0x0B0908));
    let pieces: Vec<(f32, f32)> = match state {
        State::Needs => vec![(8.0, 56.0), (70.0, 16.0)],
        State::Limit => vec![(0.0, 38.0), (62.0, 38.0)],
        State::Offline => vec![(0.0, 26.0), (37.0, 26.0), (74.0, 26.0)],
        State::Thinking => (0..((level / 14.3).round().max(1.0) as usize)).map(|i| (i as f32 * 14.3, 10.5)).collect(),
        _ => vec![(0.0, level)],
    };
    let mut bars = Path::new();
    for (from, long) in pieces {
        let (from, long) = (from / 100.0 * 56.0, long / 100.0 * 56.0);
        if edge.side() {
            bars.round_rect(x, y + 56.0 - from - long, bw, long, 3.0);
        } else {
            bars.round_rect(x + from, y, long, bh, 3.0);
        }
    }
    let halo = match state {
        State::Offline => state.halo().alpha(0.2),
        _ => state.halo(),
    };
    // CSS's box-shadow 0 0 8px 1px: blurred by half of 8, one pixel larger.
    c.blurred(4.0, 1.0, |c| c.fill(&bars, halo));
    let (edge_color, hot) = state.bar();
    c.fill_with(&bars, |px, py| {
        let t = if edge.side() { (px - x) / bw } else { (py - y) / bh };
        edge_color.mix(hot, 1.0 - (2.0 * t.clamp(0.0, 1.0) - 1.0).abs())
    });
    c.finish()
}
