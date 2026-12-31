//! Shapes into pixels: outlines filled with exact coverage, blur, and layers over each other.
//! Colours are blended the way browsers do it, so the result matches the design's pictures.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn hex(rgb: u32) -> Color {
        Color { r: ((rgb >> 16) & 255) as f32 / 255.0, g: ((rgb >> 8) & 255) as f32 / 255.0, b: (rgb & 255) as f32 / 255.0, a: 1.0 }
    }
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    pub fn mix(self, other: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color { r: m(self.r, other.r), g: m(self.g, other.g), b: m(self.b, other.b), a: m(self.a, other.a) }
    }
}

/// x' = a*x + c*y + e, y' = b*x + d*y + f, as in SVG's matrix().
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Turn {
    pub const NONE: Turn = Turn { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    pub fn scale(s: f32) -> Turn {
        Turn { a: s, d: s, ..Turn::NONE }
    }
    pub fn at(x: f32, y: f32) -> Turn {
        Turn { e: x, f: y, ..Turn::NONE }
    }
    /// This one first, then `next`.
    pub fn then(self, n: Turn) -> Turn {
        Turn {
            a: n.a * self.a + n.c * self.b,
            b: n.b * self.a + n.d * self.b,
            c: n.a * self.c + n.c * self.d,
            d: n.b * self.c + n.d * self.d,
            e: n.a * self.e + n.c * self.f + n.e,
            f: n.b * self.e + n.d * self.f + n.f,
        }
    }
    pub fn point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
}

/// An outline: closed contours of straight pieces, short enough that curves look like curves.
#[derive(Clone, Debug, Default)]
pub struct Path {
    contours: Vec<Vec<(f32, f32)>>,
}

const KAPPA: f32 = 0.552_284_8;

impl Path {
    pub fn new() -> Path {
        Path::default()
    }
    pub fn is_empty(&self) -> bool {
        self.contours.iter().all(|c| c.len() < 3)
    }
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(vec![(x, y)]);
    }
    fn last(&self) -> (f32, f32) {
        self.contours.last().and_then(|c| c.last()).copied().unwrap_or((0.0, 0.0))
    }
    pub fn line_to(&mut self, x: f32, y: f32) {
        if self.contours.is_empty() {
            self.move_to(0.0, 0.0);
        }
        self.contours.last_mut().unwrap().push((x, y));
    }
    pub fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x0, y0) = self.last();
        self.curve_to(x0 + (x1 - x0) * 2.0 / 3.0, y0 + (y1 - y0) * 2.0 / 3.0, x + (x1 - x) * 2.0 / 3.0, y + (y1 - y) * 2.0 / 3.0, x, y);
    }
    pub fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.last();
        const N: usize = 14;
        for i in 1..=N {
            let t = i as f32 / N as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to(a * x0 + b * x1 + c * x2 + d * x, a * y0 + b * y1 + c * y2 + d * y);
        }
    }
    /// SVG's elliptical arc, from the last point to (x, y).
    pub fn arc_to(&mut self, rx: f32, ry: f32, large: bool, sweep: bool, x: f32, y: f32) {
        let (x0, y0) = self.last();
        if rx == 0.0 || ry == 0.0 || (x0 == x && y0 == y) {
            return self.line_to(x, y);
        }
        let (dx, dy) = ((x0 - x) / 2.0, (y0 - y) / 2.0);
        let grow = (dx * dx / (rx * rx) + dy * dy / (ry * ry)).sqrt().max(1.0);
        let (rx, ry) = (rx * grow, ry * grow);
        let top = (rx * rx * ry * ry - rx * rx * dy * dy - ry * ry * dx * dx).max(0.0);
        let k = (top / (rx * rx * dy * dy + ry * ry * dx * dx)).sqrt() * if large == sweep { -1.0 } else { 1.0 };
        let (cx1, cy1) = (k * rx * dy / ry, -k * ry * dx / rx);
        let (cx, cy) = (cx1 + (x0 + x) / 2.0, cy1 + (y0 + y) / 2.0);
        let from = ((dy - cy1) / ry).atan2((dx - cx1) / rx);
        let mut turn = ((-dy - cy1) / ry).atan2((-dx - cx1) / rx) - from;
        let full = std::f32::consts::TAU;
        if sweep && turn < 0.0 {
            turn += full;
        } else if !sweep && turn > 0.0 {
            turn -= full;
        }
        let n = ((turn.abs() * rx.max(ry)).sqrt() * 6.0).ceil().clamp(6.0, 96.0) as usize;
        for i in 1..=n {
            let a = from + turn * i as f32 / n as f32;
            self.line_to(cx + rx * a.cos(), cy + ry * a.sin());
        }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32) {
        self.move_to(cx, cy - r);
        self.arc_to(r, r, true, true, cx - 0.001, cy - r);
    }
    /// The same the other way round, which cuts a hole.
    pub fn hole(&mut self, cx: f32, cy: f32, r: f32) {
        self.move_to(cx, cy - r);
        self.arc_to(r, r, true, false, cx + 0.001, cy - r);
    }
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let r = r.min(w / 2.0).min(h / 2.0);
        self.round_rect4(x, y, w, h, [r, r, r, r]);
    }
    /// Corners: top left, top right, bottom right, bottom left.
    pub fn round_rect4(&mut self, x: f32, y: f32, w: f32, h: f32, r: [f32; 4]) {
        let k = 1.0 - KAPPA;
        self.move_to(x + r[0], y);
        self.line_to(x + w - r[1], y);
        self.curve_to(x + w - r[1] * k, y, x + w, y + r[1] * k, x + w, y + r[1]);
        self.line_to(x + w, y + h - r[2]);
        self.curve_to(x + w, y + h - r[2] * k, x + w - r[2] * k, y + h, x + w - r[2], y + h);
        self.line_to(x + r[3], y + h);
        self.curve_to(x + r[3] * k, y + h, x, y + h - r[3] * k, x, y + h - r[3]);
        self.line_to(x, y + r[0]);
        self.curve_to(x, y + r[0] * k, x + r[0] * k, y, x + r[0], y);
    }
    #[allow(clippy::too_many_arguments)]
    /// Part of a ring, from the top and clockwise, in turns (0 to 1), with round or flat ends.
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, width: f32, from: f32, length: f32, round: bool) {
        let half = width / 2.0;
        if length >= 0.999 {
            self.circle(cx, cy, r + half);
            self.hole(cx, cy, r - half);
            return;
        }
        let at = |t: f32, r: f32| {
            let a = t * std::f32::consts::TAU;
            (cx + r * a.sin(), cy - r * a.cos())
        };
        let n = (length * 96.0).ceil().max(1.0) as usize;
        let (x, y) = at(from, r - half);
        self.move_to(x, y);
        let outer = at(from, r + half);
        if round {
            self.arc_to(half, half, true, true, outer.0, outer.1);
        } else {
            self.line_to(outer.0, outer.1);
        }
        for i in 1..=n {
            let p = at(from + length * i as f32 / n as f32, r + half);
            self.line_to(p.0, p.1);
        }
        let inner = at(from + length, r - half);
        if round {
            self.arc_to(half, half, true, true, inner.0, inner.1);
        } else {
            self.line_to(inner.0, inner.1);
        }
        for i in (0..n).rev() {
            let p = at(from + length * i as f32 / n as f32, r - half);
            self.line_to(p.0, p.1);
        }
    }
    /// The commands of an SVG path that the design's icons use.
    pub fn svg(d: &str) -> Path {
        let mut p = Path::new();
        let mut n = Numbers { text: d.as_bytes(), at: 0 };
        let (mut cmd, mut x, mut y, mut start) = (b'M', 0.0f32, 0.0f32, (0.0f32, 0.0f32));
        loop {
            match n.command() {
                Some(c) => cmd = c,
                None if n.done() => return p,
                None => {}
            }
            let rel = cmd.is_ascii_lowercase();
            let (bx, by) = if rel { (x, y) } else { (0.0, 0.0) };
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    (x, y) = (bx + n.next(), by + n.next());
                    p.move_to(x, y);
                    start = (x, y);
                    cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => {
                    (x, y) = (bx + n.next(), by + n.next());
                    p.line_to(x, y);
                }
                b'H' => {
                    x = bx + n.next();
                    p.line_to(x, y);
                }
                b'V' => {
                    y = by + n.next();
                    p.line_to(x, y);
                }
                b'C' => {
                    let v: Vec<f32> = (0..6).map(|i| n.next() + if i % 2 == 0 { bx } else { by }).collect();
                    p.curve_to(v[0], v[1], v[2], v[3], v[4], v[5]);
                    (x, y) = (v[4], v[5]);
                }
                b'A' => {
                    let (rx, ry, _, large, sweep) = (n.next(), n.next(), n.next(), n.flag(), n.flag());
                    (x, y) = (bx + n.next(), by + n.next());
                    p.arc_to(rx, ry, large, sweep, x, y);
                }
                b'Z' => {
                    (x, y) = start;
                    if n.done() {
                        return p;
                    }
                }
                _ => return p,
            }
        }
    }
    pub fn turned(&self, t: Turn) -> Path {
        Path { contours: self.contours.iter().map(|c| c.iter().map(|p| t.point(*p)).collect()).collect() }
    }
    pub fn add(&mut self, other: Path) {
        self.contours.extend(other.contours);
    }
    /// Left, top, right, bottom.
    pub fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        self.contours.iter().flatten().fold(None, |b, &(x, y)| {
            Some(match b {
                None => (x, y, x, y),
                Some((l, t, r, m)) => (l.min(x), t.min(y), r.max(x), m.max(y)),
            })
        })
    }
}

struct Numbers<'a> {
    text: &'a [u8],
    at: usize,
}

impl Numbers<'_> {
    fn skip(&mut self) {
        while self.at < self.text.len() && matches!(self.text[self.at], b' ' | b',' | b'\n' | b'\t') {
            self.at += 1;
        }
    }
    fn done(&mut self) -> bool {
        self.skip();
        self.at >= self.text.len()
    }
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.text.get(self.at)?;
        if !c.is_ascii_alphabetic() {
            return None;
        }
        self.at += 1;
        Some(c)
    }
    // A flag of an arc is one digit, even right before the next number: "0 01.7.7".
    fn flag(&mut self) -> bool {
        self.skip();
        let on = self.text.get(self.at) == Some(&b'1');
        self.at += 1;
        on
    }
    fn next(&mut self) -> f32 {
        self.skip();
        let from = self.at;
        let mut dot = false;
        while let Some(&c) = self.text.get(self.at) {
            let sign = (c == b'-' || c == b'+') && self.at == from;
            if c == b'.' {
                if dot {
                    break;
                }
                dot = true;
            } else if !c.is_ascii_digit() && !sign {
                break;
            }
            self.at += 1;
        }
        if self.at == from {
            self.at += 1; // never stuck on something unexpected
            return 0.0;
        }
        std::str::from_utf8(&self.text[from..self.at]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }
}

/// How much of each pixel a shape covers, over the part of the canvas it touches.
struct Coverage {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    a: Vec<f32>,
}

fn cover(path: &Path, width: usize, height: usize) -> Option<Coverage> {
    let (l, t, r, b) = path.bounds()?;
    let x = l.floor().max(0.0) as usize;
    let y = t.floor().max(0.0) as usize;
    let w = (r.ceil().min(width as f32) as usize).checked_sub(x)?;
    let h = (b.ceil().min(height as f32) as usize).checked_sub(y)?;
    if w == 0 || h == 0 {
        return None;
    }
    // Each edge adds, per row, how much it changes the area to its right. Summed along a row,
    // that's the exact coverage. One extra column takes what falls beyond the right side.
    let step = w + 2;
    let mut a = vec![0.0f32; step * h];
    let mut edge = |p0: (f32, f32), p1: (f32, f32)| {
        if p0.1 == p1.1 {
            return;
        }
        let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
        let slope = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut px = p0.0 - x as f32;
        let (top, bottom) = (p0.1 - y as f32, (p1.1 - y as f32).min(h as f32));
        if top < 0.0 {
            px -= top * slope;
        }
        for row in top.max(0.0) as usize..bottom.max(0.0).ceil() as usize {
            let line = row * step;
            let dy = (row as f32 + 1.0).min(bottom) - (row as f32).max(top);
            let next = px + slope * dy;
            let d = dy * dir;
            let (x0, x1) = if px < next { (px, next) } else { (next, px) };
            let (x0, x1) = (x0.clamp(0.0, w as f32), x1.clamp(0.0, w as f32));
            px = next;
            let x0f = x0.floor();
            let first = x0f as usize;
            let x1c = x1.ceil();
            if x1c as usize <= first + 1 {
                let mid = 0.5 * (x0 + x1) - x0f;
                a[line + first] += d - d * mid;
                a[line + first + 1] += d * mid;
            } else {
                let s = 1.0 / (x1 - x0);
                let f0 = x0 - x0f;
                let a0 = 0.5 * s * (1.0 - f0) * (1.0 - f0);
                let f1 = x1 - x1c + 1.0;
                let am = 0.5 * s * f1 * f1;
                a[line + first] += d * a0;
                if x1c as usize == first + 2 {
                    a[line + first + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - f0);
                    a[line + first + 1] += d * (a1 - a0);
                    for xi in first + 2..x1c as usize - 1 {
                        a[line + xi] += d * s;
                    }
                    let a2 = a1 + (x1c - x0f - 3.0) * s;
                    a[line + x1c as usize - 1] += d * (1.0 - a2 - am);
                }
                a[line + x1c as usize] += d * am;
            }
        }
    };
    for c in &path.contours {
        if c.len() < 3 {
            continue;
        }
        for i in 0..c.len() {
            edge(c[i], c[(i + 1) % c.len()]);
        }
    }
    for row in a.chunks_mut(step) {
        let mut sum = 0.0;
        for v in row {
            sum += *v;
            *v = sum.abs().min(1.0);
        }
    }
    Some(Coverage { x, y, w, h, a })
}

/// A picture being drawn: colours with their transparency multiplied in, 0 to 1.
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    px: Vec<[f32; 4]>,
    base: Turn,
    /// The part that was painted on: left, top, right, bottom. Blurring and laying over look
    /// only there.
    used: (usize, usize, usize, usize),
    /// An empty layer, kept for the next blur: making one anew each time is slow for a panel.
    spare: Vec<[f32; 4]>,
}

const NOTHING: (usize, usize, usize, usize) = (usize::MAX, usize::MAX, 0, 0);

impl Canvas {
    /// A canvas for this many units, at the screen's scale. (ox, oy) is where its corner lies.
    pub fn new(w: f32, h: f32, scale: f32, ox: f32, oy: f32) -> Canvas {
        let (pw, ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        Canvas { w: pw, h: ph, scale, px: vec![[0.0; 4]; pw * ph], base: Turn::at(-ox, -oy).then(Turn::scale(scale)), used: NOTHING, spare: Vec::new() }
    }
    fn layer(&mut self) -> Canvas {
        let px = if self.spare.is_empty() { vec![[0.0; 4]; self.w * self.h] } else { std::mem::take(&mut self.spare) };
        Canvas { w: self.w, h: self.h, scale: self.scale, px, base: self.base, used: NOTHING, spare: Vec::new() }
    }
    pub fn fill(&mut self, path: &Path, color: Color) {
        self.fill_with(path, |_, _| color);
    }
    /// Fills with a colour for each place, in units.
    pub fn fill_with(&mut self, path: &Path, color: impl Fn(f32, f32) -> Color) {
        let Some(c) = cover(&path.turned(self.base), self.w, self.h) else { return };
        self.uses((c.x, c.y, c.x + c.w, c.y + c.h));
        for y in 0..c.h {
            for x in 0..c.w {
                let cov = c.a[y * (c.w + 2) + x];
                if cov < 0.002 {
                    continue;
                }
                let ux = ((c.x + x) as f32 + 0.5 - self.base.e) / self.scale;
                let uy = ((c.y + y) as f32 + 0.5 - self.base.f) / self.scale;
                let col = color(ux, uy);
                let a = col.a * cov;
                blend(&mut self.px[(c.y + y) * self.w + c.x + x], [col.r * a, col.g * a, col.b * a, a]);
            }
        }
    }
    /// Draws something blurred, `blur` units wide (CSS's blur()), at this opacity.
    pub fn blurred(&mut self, blur: f32, opacity: f32, paint: impl FnOnce(&mut Canvas)) {
        let mut layer = self.layer();
        paint(&mut layer);
        layer.soften(blur * self.scale);
        self.over(&layer, opacity);
        // Wiped where it was used, and put away.
        let (l, t, r, b) = layer.used;
        for y in t..b {
            layer.px[y * layer.w + l..y * layer.w + r].fill([0.0; 4]);
        }
        self.spare = layer.px;
    }
    fn uses(&mut self, r: (usize, usize, usize, usize)) {
        let u = &mut self.used;
        *u = (u.0.min(r.0), u.1.min(r.1), u.2.max(r.2), u.3.max(r.3));
    }
    pub fn over(&mut self, other: &Canvas, opacity: f32) {
        let (l, t, r, b) = other.used;
        if l >= r || t >= b {
            return;
        }
        self.uses(other.used);
        for y in t..b {
            let row = y * self.w;
            for (d, s) in self.px[row + l..row + r].iter_mut().zip(&other.px[row + l..row + r]) {
                if s[3] > 0.0 {
                    blend(d, [s[0] * opacity, s[1] * opacity, s[2] * opacity, s[3] * opacity]);
                }
            }
        }
    }
    /// Takes away what a shape covers.
    pub fn cut(&mut self, path: &Path) {
        let Some(c) = cover(&path.turned(self.base), self.w, self.h) else { return };
        for y in 0..c.h {
            for x in 0..c.w {
                let keep = 1.0 - c.a[y * (c.w + 2) + x];
                for v in &mut self.px[(c.y + y) * self.w + c.x + x] {
                    *v *= keep;
                }
            }
        }
    }
    /// A Gaussian, one direction after the other: a true one when it's narrow, and three running
    /// averages, which nobody can tell from it, when it's wide. Those cost the same at any width.
    fn soften(&mut self, sigma: f32) {
        let (left, top, right, bottom) = self.used;
        if sigma < 0.1 || left >= right || top >= bottom {
            return;
        }
        let r = (sigma * 3.0).ceil() as usize;
        let k: Vec<f32> = (0..=r).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
        let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
        let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
        let (w, h) = (self.w, self.h);
        let (x0, y0, x1, y1) = (left.saturating_sub(r), top.saturating_sub(r), (right + r).min(w), (bottom + r).min(h));
        self.used = (x0, y0, x1, y1);
        let mut line = vec![[0.0f32; 4]; w.max(h)];
        if sigma > 3.0 {
            let boxes = boxes(sigma);
            let mut other = line.clone();
            let mut pass = |px: &mut [[f32; 4]], start: usize, step: usize, n: usize| {
                for (i, l) in line[..n].iter_mut().enumerate() {
                    *l = px[start + i * step];
                }
                if line[..n].iter().all(|p| p[3] == 0.0) {
                    return;
                }
                for r in boxes {
                    average(&line[..n], &mut other[..n], r);
                    std::mem::swap(&mut line, &mut other);
                }
                for (i, l) in line[..n].iter().enumerate() {
                    px[start + i * step] = *l;
                }
            };
            for y in top..bottom {
                pass(&mut self.px, y * w + x0, 1, x1 - x0);
            }
            for x in x0..x1 {
                pass(&mut self.px, y0 * w + x, w, y1 - y0);
            }
            return;
        }
        let mut pass = |px: &mut [[f32; 4]], start: usize, step: usize, n: usize| {
            for (i, l) in line[..n].iter_mut().enumerate() {
                *l = px[start + i * step];
            }
            if line[..n].iter().all(|p| p[3] == 0.0) {
                return;
            }
            for i in 0..n {
                let mut out = [0.0f32; 4];
                for (j, kv) in k.iter().enumerate() {
                    if i + j < n {
                        for c in 0..4 {
                            out[c] += line[i + j][c] * kv;
                        }
                    }
                    if j > 0 && i >= j {
                        for c in 0..4 {
                            out[c] += line[i - j][c] * kv;
                        }
                    }
                }
                px[start + i * step] = out;
            }
        };
        for y in top..bottom {
            pass(&mut self.px, y * w + x0, 1, x1 - x0);
        }
        for x in x0..x1 {
            pass(&mut self.px, y0 * w + x, w, y1 - y0);
        }
    }
    pub fn finish(self) -> Bitmap {
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        let px = self.px.iter().map(|p| to(p[3]) << 24 | to(p[0]) << 16 | to(p[1]) << 8 | to(p[2])).collect();
        Bitmap { w: self.w, h: self.h, px }
    }
}

/// Half widths of three averages that together spread like a Gaussian this wide.
fn boxes(sigma: f32) -> [usize; 3] {
    let v = 12.0 * sigma * sigma;
    let mut low = (v / 3.0 + 1.0).sqrt().floor() as i32;
    if low % 2 == 0 {
        low -= 1;
    }
    let l = low as f32;
    let small = ((v - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round() as i32;
    [0, 1, 2].map(|i| ((if i < small { low } else { low + 2 }) as usize - 1) / 2)
}

/// Each value becomes the average of those up to `r` away. Beyond the ends there's nothing.
fn average(from: &[[f32; 4]], to: &mut [[f32; 4]], r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    let n = from.len();
    // In double precision, so the sum doesn't drift along a long line.
    let mut sum = [0.0f64; 4];
    for p in &from[..r.min(n)] {
        for c in 0..4 {
            sum[c] += p[c] as f64;
        }
    }
    for i in 0..n {
        if i + r < n {
            for c in 0..4 {
                sum[c] += from[i + r][c] as f64;
            }
        }
        if i > r {
            for c in 0..4 {
                sum[c] -= from[i - r - 1][c] as f64;
            }
        }
        for c in 0..4 {
            to[i][c] = (sum[c] as f32 * k).max(0.0);
        }
    }
}

fn blend(d: &mut [f32; 4], s: [f32; 4]) {
    let keep = 1.0 - s[3];
    for c in 0..4 {
        d[c] = s[c] + d[c] * keep;
    }
}

/// A finished picture, one number per pixel: 0xAARRGGBB, with the transparency multiplied in.
#[derive(Clone, PartialEq)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(p: &Path) -> f32 {
        cover(p, 100, 100).map_or(0.0, |c| c.a.iter().sum())
    }

    #[test]
    fn shapes_cover_exactly_their_area() {
        let mut p = Path::new();
        p.round_rect(10.25, 10.5, 20.0, 10.0, 0.0);
        // The spare columns repeat the running sum, which is zero past the shape.
        assert!((area(&p) - 200.0).abs() < 0.1, "{}", area(&p));
        let mut p = Path::new();
        p.circle(50.0, 50.0, 20.0);
        p.hole(50.0, 50.0, 10.0);
        assert!((area(&p) - std::f32::consts::PI * 300.0).abs() < 2.0, "{}", area(&p));
    }

    #[test]
    fn a_ring_is_as_long_as_it_says() {
        let mut p = Path::new();
        p.ring(50.0, 50.0, 30.0, 4.0, 0.0, 0.5, false);
        assert!((area(&p) - std::f32::consts::PI * 30.0 * 4.0).abs() < 2.0, "{}", area(&p));
    }

    #[test]
    fn reads_the_tight_numbers_of_the_design_s_icons() {
        let moon = Path::svg("M21.300 14.700A9.600 9.600 0 1 1 9.300 2.700a.7.7 0 0 1 .86.950 7.700 7.700 0 0 0 10.190 10.190.7.7 0 0 1 .950.860Z");
        let (l, t, r, b) = moon.bounds().unwrap();
        assert!((2.0..3.0).contains(&l) && (2.0..3.5).contains(&t) && (21.0..21.6).contains(&r) && (20.0..22.5).contains(&b), "{l} {t} {r} {b}");
    }

    #[test]
    fn blur_keeps_the_amount_of_light() {
        let mut c = Canvas::new(60.0, 60.0, 1.0, 0.0, 0.0);
        let mut p = Path::new();
        p.round_rect(25.0, 25.0, 10.0, 10.0, 0.0);
        c.blurred(3.0, 1.0, |c| c.fill(&p, Color::hex(0xffffff)));
        let sum: f32 = c.px.iter().map(|p| p[3]).sum();
        assert!((sum - 100.0).abs() < 1.0, "{sum}");
    }

    #[test]
    fn the_quick_blur_looks_like_the_true_one() {
        let at = |sigma: f32, x: usize| {
            let mut c = Canvas::new(120.0, 21.0, 1.0, 0.0, 0.0);
            let mut p = Path::new();
            p.round_rect(0.0, -200.0, 60.0, 400.0, 0.0);
            c.blurred(sigma, 1.0, |c| c.fill(&p, Color::hex(0xffffff)));
            c.px[10 * 120 + x][3] / c.px[10 * 120 + 30][3]
        };
        // An edge blurred by a Gaussian is half as bright at the edge, 16% one width beyond it.
        assert!((at(8.0, 60) - 0.475).abs() < 0.03, "{}", at(8.0, 60));
        assert!((at(8.0, 68) - 0.16).abs() < 0.03, "{}", at(8.0, 68));
        assert!((at(8.0, 76) - 0.025).abs() < 0.02, "{}", at(8.0, 76));
    }

    #[test]
    fn a_shape_partly_outside_the_canvas_is_cut_off_cleanly() {
        let mut c = Canvas::new(10.0, 10.0, 1.0, 0.0, 0.0);
        let mut p = Path::new();
        p.round_rect(-5.0, -5.0, 10.0, 30.0, 0.0);
        c.fill(&p, Color::hex(0xffffff));
        let b = c.finish();
        assert_eq!(b.px[4], 0xffff_ffff);
        assert_eq!(b.px[5], 0);
        assert_eq!(b.px[9 * 10], 0xffff_ffff);
    }
}
