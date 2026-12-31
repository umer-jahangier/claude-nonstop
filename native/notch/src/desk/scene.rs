//! Whole pictures out of parts, for Linux, where nobody puts pictures on top of each other or
//! moves them for a program: the panel at any moment between closed and open.

use super::pictures::{strip, Strip};
use notch_core::draw::{self, HALO};
use notch_core::model::Edge;
use notch_core::motion::STEPS_A_SECOND;
use notch_core::panel::{self, Panel, SHADOW};
use notch_core::place::Area;
use notch_core::raster::{Bitmap, Canvas, Color, Turn};

/// How long one step is shown.
pub const STEP_MS: u32 = (1000.0 / STEPS_A_SECOND) as u32;

/// A picture that others are laid on.
#[derive(Clone)]
pub struct Sheet {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

fn blend(d: u32, s: u32, alpha: u32) -> u32 {
    let part = |shift: u32| ((s >> shift & 0xFF) * alpha + 127) / 255;
    let keep = 255 - part(24);
    let mix = |shift: u32| (part(shift) + ((d >> shift & 0xFF) * keep + 127) / 255).min(255) << shift;
    mix(24) | mix(16) | mix(8) | mix(0)
}

impl Sheet {
    pub fn new(w: usize, h: usize) -> Sheet {
        Sheet { w, h, px: vec![0; w * h] }
    }
    pub fn lay(&mut self, b: &Bitmap, x: i32, y: i32, alpha: f32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        if a == 0 {
            return;
        }
        for row in 0..b.h as i32 {
            let ty = y + row;
            if ty < 0 || ty >= self.h as i32 {
                continue;
            }
            for col in x.max(0)..(x + b.w as i32).min(self.w as i32) {
                let s = b.px[row as usize * b.w + (col - x) as usize];
                if s != 0 {
                    let d = &mut self.px[ty as usize * self.w + col as usize];
                    *d = blend(*d, s, a);
                }
            }
        }
    }
    /// Keeps only what lies inside this shape.
    pub fn cut(&mut self, shape: &Bitmap) {
        for (d, s) in self.px.iter_mut().zip(&shape.px) {
            if s >> 24 != 255 {
                *d = blend(0, *d, s >> 24);
            }
        }
    }
    /// A small, blurred picture, stretched over the whole sheet.
    pub fn lay_stretched(&mut self, b: &Bitmap, alpha: f32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        for y in 0..self.h {
            let from = (y * b.h / self.h) * b.w;
            for x in 0..self.w {
                let s = b.px[from + x * b.w / self.w];
                if s != 0 {
                    let d = &mut self.px[y * self.w + x];
                    *d = blend(*d, s, a);
                }
            }
        }
    }
}

fn part(k: f32, a: f32, b: f32) -> f32 {
    ((k - a) / (b - a)).clamp(0.0, 1.0)
}

/// The panel at any moment between closed and open, drawn as one picture.
pub struct Scene {
    pub edge: Edge,
    pub scale: f32,
    pub open: Area,
    closed: Option<(Area, Bitmap)>,
    shadow: Bitmap,
    page: Bitmap,
    pub strips: Vec<Strip>,
    mark: Option<(Bitmap, i32, i32)>,
    /// Shadow and shape at rest.
    ground: Option<Sheet>,
    room: f32,
}

impl Scene {
    pub fn new(edge: Edge, scale: f32, open: Area, closed: Option<(Area, Bitmap)>, page: &Panel, moving: bool) -> Scene {
        let mut s = Scene { edge, scale, open, shadow: panel::shadow(edge, closed.is_none(), 0.5), closed, page: page.bitmap.clone(), strips: Vec::new(), mark: None, ground: None, room: (SHADOW * scale).round() };
        s.set(page, moving);
        s
    }
    /// The window it needs: the panel and its shadow.
    pub fn window(&self) -> Area {
        Area::new(self.open.x - self.room, self.open.y - self.room, self.open.w + 2.0 * self.room, self.open.h + 2.0 * self.room)
    }
    pub fn set(&mut self, page: &Panel, moving: bool) {
        self.page = page.bitmap.clone();
        let r = self.room / self.scale;
        self.strips = page.icons.iter().map(|i| strip(i.state, (i.x + r, i.y + r), i.size, self.scale, moving)).collect();
    }
    pub fn mark(&mut self, m: Option<(Bitmap, f32, f32)>) {
        self.mark = m.map(|(b, x, y)| (b, (x * self.scale + self.room).round() as i32, (y * self.scale + self.room).round() as i32));
    }
    /// Where it shrinks to: the closed notch may have become a line meanwhile.
    pub fn close_into(&mut self, to: Option<Area>) {
        if let (Some((at, _)), Some(to)) = (&mut self.closed, to) {
            *at = to;
        }
    }
    fn sheet(&self) -> Sheet {
        let w = self.window();
        Sheet::new(w.w as usize, w.h as usize)
    }
    /// The black shape between closed (0) and open (1).
    fn shape(&self, closed: &Area, k: f32) -> Bitmap {
        let (s, o) = (self.scale, self.open);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let (x, y, w, h) = (mix(closed.x, o.x), mix(closed.y, o.y), mix(closed.w, o.w), mix(closed.h, o.h));
        let (l, t) = if self.edge.side() { (h, w) } else { (w, h) };
        let round = (12.0 + 12.0 * (k * 2.0).clamp(0.0, 1.0)).min(t / s * 0.6);
        let window = self.window();
        let mut c = Canvas::new(window.w / s, window.h / s, s, window.x / s, window.y / s);
        c.fill(&draw::notch_path(l / s, t / s, 6.0, round, self.edge).turned(Turn::at(x / s, y / s)), Color::hex(0));
        c.finish()
    }
    /// The whole picture. `step` moves the icons.
    pub fn at(&mut self, k: f32, step: usize) -> Sheet {
        let content = part(k, 0.35, 0.8);
        let mut inside = None;
        let mut sheet = if k == 1.0 {
            if self.ground.is_none() {
                let mut g = self.sheet();
                g.lay_stretched(&self.shadow, 1.0);
                if let Some((at, _)) = &self.closed {
                    let shape = self.shape(at, 1.0);
                    g.lay(&shape, 0, 0, 1.0);
                }
                self.ground = Some(g);
            }
            self.ground.clone().expect("just made")
        } else {
            let mut g = self.sheet();
            g.lay_stretched(&self.shadow, part(k, 0.3, 1.0));
            if let Some((at, was)) = &self.closed {
                let shape = self.shape(at, k);
                g.lay(&shape, 0, 0, 1.0);
                // What the panel says never sticks out of it, while it's still growing.
                inside = Some(shape);
                let halo = HALO * self.scale;
                g.lay(was, (at.x - self.open.x + self.room - halo) as i32, (at.y - self.open.y + self.room - halo) as i32, 1.0 - k * 5.0);
            }
            g
        };
        // The widget's panel has no notch to grow out of: it appears as a whole.
        let light = if self.closed.is_some() { content } else { part(k, 0.0, 0.6) };
        if light == 0.0 {
            return sheet;
        }
        let room = self.room as i32;
        let write = |sheet: &mut Sheet, light: f32| {
            sheet.lay(&self.page, room, room, light);
            if let Some((b, x, y)) = &self.mark {
                sheet.lay(b, *x, *y, light);
            }
            for s in &self.strips {
                sheet.lay(&s.frames[step % s.frames.len()], s.x, s.y, light);
            }
        };
        match inside {
            Some(shape) => {
                let mut content = self.sheet();
                write(&mut content, light);
                content.cut(&shape);
                sheet.lay(&Bitmap { w: content.w, h: content.h, px: content.px }, 0, 0, 1.0);
            }
            None => write(&mut sheet, light),
        }
        sheet
    }
    pub fn moves(&self) -> bool {
        self.strips.iter().any(|s| s.frames.len() > 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notch_core::model::{example, State, Still};

    #[test]
    fn pictures_lie_on_each_other_as_light_does() {
        assert_eq!(blend(0, 0xFFFF_7A1A, 255), 0xFFFF_7A1A);
        assert_eq!(blend(0xFF00_0000, 0x8080_8080, 255), 0xFF80_8080);
        assert_eq!(blend(0xFFFF_FFFF, 0xFF00_0000, 0), 0xFFFF_FFFF);
        let mut s = Sheet::new(4, 4);
        let b = Bitmap { w: 2, h: 2, px: vec![0xFFFF_FFFF; 4] };
        s.lay(&b, 3, 3, 1.0);
        s.lay(&b, -1, -1, 1.0);
        assert_eq!(s.px.iter().filter(|p| **p != 0).count(), 2, "cut off at the edges");
    }

    /// Set NOTCH_PICTURES=<folder> to look at them.
    #[test]
    fn the_panel_grows_out_of_the_notch() {
        let snapshot = example(State::Working, 1_798_000_000_000);
        let page = panel::panel(&snapshot, true, &|_| true, &Still(1_798_000_000_000), 1.0, panel::Body::Black);
        let closed = draw::closed(State::Working, Edge::Top, (80.0, 60.0), None, 1.0);
        let mut s = Scene::new(Edge::Top, 1.0, Area::new(774.0, 0.0, 372.0, 440.0), Some((Area::new(924.0, 0.0, 72.0, 28.0), closed)), &page, true);
        let solid = |sheet: &Sheet, x: usize, y: usize| sheet.px[(y + 64) * sheet.w + x + 64] >> 24;
        let start = s.at(0.0, 0);
        assert!(solid(&start, 186, 10) == 255 && solid(&start, 20, 200) == 0);
        let half = s.at(0.5, 0);
        assert!(solid(&half, 186, 200) == 255 && solid(&half, 10, 400) < 200);
        let shape = s.shape(&Area::new(924.0, 0.0, 72.0, 28.0), 0.5);
        let bright = |p: u32| (p >> 8 & 0xFF) > 40;
        assert!(half.px.iter().any(|p| bright(*p)) && half.px.iter().zip(&shape.px).all(|(p, s)| !bright(*p) || *s != 0), "nothing it says sticks out of it");
        let open = s.at(1.0, 0);
        assert!(solid(&open, 20, 400) == 255 && solid(&open, 186, 200) == 255);
        assert!(open.px == s.at(1.0, 0).px && open.px != s.at(1.0, 3).px, "only the icons move");
        if let Some(dir) = std::env::var_os("NOTCH_PICTURES") {
            for (name, sheet) in [("grow-0", start), ("grow-5", half), ("grow-10", open)] {
                let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", sheet.w, sheet.h).into_bytes();
                for p in &sheet.px {
                    out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
                }
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.pam")), out).unwrap();
            }
        }
    }
}
