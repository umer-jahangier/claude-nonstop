//! The closed notch on the screen: its shape, icon and rings, the thin line over apps, and the
//! changes between them. Pictures are drawn when what they show changes, and never otherwise.

use super::compose::{Composer, Group, Picture, Stage};
use notch_core::draw::{self, Motion, HALO};
use notch_core::model::{Edge, State};
use notch_core::motion::{Spring, CLOSE, THIN};
use notch_core::place::{Area, Shown};
use windows::core::Result;

/// Everything the closed notch shows. While this stays the same, nothing is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub shown: Shown,
    pub state: State,
    pub edge: Edge,
    /// In whole percent.
    pub left: (i32, i32),
    pub number: Option<String>,
    pub moving: bool,
    pub scale: f32,
    /// Where the closed notch stands (full size), and where the thin line does.
    pub icons: Area,
    pub thin: Area,
}

/// What a picture depends on: the same key, the same picture.
type Key = (State, Edge, (i32, i32), Option<String>, u32);

pub struct Face {
    composer: Composer,
    stage: Stage,
    /// The full-size notch, and the line: only one of them stays.
    icons: Group,
    line: Group,
    ground: Option<Picture>,
    parts: Vec<Picture>,
    thin: Option<Picture>,
    look: Option<Look>,
}

impl Face {
    pub fn new(composer: &Composer) -> Result<Face> {
        let stage = Stage::new(composer)?;
        let (icons, line) = (Group::new(composer)?, Group::new(composer)?);
        stage.root.add(&icons.visual);
        stage.root.add(&line.visual);
        Ok(Face { composer: composer.clone(), stage, icons, line, ground: None, parts: Vec::new(), thin: None, look: None })
    }

    /// Where the pictures' window lies: around the full-size notch and its light.
    fn window(l: &Look) -> Area {
        let halo = HALO * l.scale;
        Area::new(l.icons.x - halo, l.icons.y - halo, l.icons.w + 2.0 * halo, l.icons.h + 2.0 * halo)
    }

    /// Shows this. `gently` lets it move there; otherwise it's simply there (while it's dragged,
    /// or when movement isn't wanted).
    pub fn show(&mut self, new: Look, gently: bool) -> Result<()> {
        if self.look.as_ref() == Some(&new) {
            return Ok(());
        }
        let old = self.look.take();
        let same = |f: fn(&Look) -> Key| old.as_ref().is_some_and(|o| f(o) == f(&new));
        let window = Face::window(&new);
        if old.as_ref().map(Face::window) != Some(window) {
            self.stage.place(window.x as i32, window.y as i32, window.w as i32, window.h as i32);
        }
        let mut gone: Vec<Picture> = Vec::new();
        let visible = matches!(new.shown, Shown::Icons | Shown::Open);
        if visible {
            let key = |l: &Look| (l.state, l.edge, l.left, l.number.clone(), l.scale.to_bits());
            if self.ground.is_none() || !same(key) {
                let b = draw::closed(new.state, new.edge, (new.left.0 as f32, new.left.1 as f32), new.number.as_deref(), new.scale);
                match &self.ground {
                    Some(p) => p.draw(&b)?,
                    None => {
                        let p = self.stage.picture(&b)?;
                        // Under the icon, whose pictures may be there already.
                        for part in self.parts.drain(..) {
                            self.icons.remove(&part.visual);
                            gone.push(part);
                        }
                        self.icons.add(&p.visual);
                        self.ground = Some(p);
                    }
                }
            }
            let icon = |l: &Look| (l.state, l.edge, (l.moving as i32, 0), l.number.clone(), l.scale.to_bits());
            if self.parts.is_empty() || !same(icon) {
                for part in self.parts.drain(..) {
                    self.icons.remove(&part.visual);
                    gone.push(part);
                }
                let (at, _, _) = draw::closed_places(new.edge, new.number.as_deref());
                self.parts = icon_pictures(&self.stage, &self.icons, new.state, (at.0 + HALO, at.1 + HALO), 15.0, new.scale, new.moving)?;
            }
        }
        if new.shown == Shown::Thin {
            let key = |l: &Look| (l.state, l.edge, (l.left.0, 0), None, l.scale.to_bits());
            if self.thin.is_none() || !same(key) {
                let b = draw::thin(new.state, new.edge, (new.left.0 as f32).max(1.0), new.scale);
                match &self.thin {
                    Some(p) => p.draw(&b)?,
                    None => {
                        let p = self.stage.picture(&b)?;
                        self.line.add(&p.visual);
                        self.thin = Some(p);
                    }
                }
            }
        }
        let before = old.as_ref().map_or(Shown::Nothing, |o| o.shown);
        let now = if visible { Shown::Icons } else { new.shown };
        let before = if before == Shown::Open { Shown::Icons } else { before };
        let halo = HALO * new.scale;
        let line_at = (new.thin.x - window.x - halo, new.thin.y - window.y - halo);
        if before != now || old.is_none() || !gently {
            self.arrange(&new, before, now, line_at, gently && old.is_some())?;
        } else {
            self.line.at(line_at.0, line_at.1);
        }
        if now == Shown::Nothing && !gently {
            self.stage.hide();
        } else {
            self.stage.place(window.x as i32, window.y as i32, window.w as i32, window.h as i32);
        }
        self.composer.show();
        if !gone.is_empty() {
            // They leave the screen with the change that replaces them, not before it.
            self.composer.settle();
        }
        self.look = Some(new);
        Ok(())
    }

    /// Moves from one form to the other: the shape shrinks towards its edge while the line comes
    /// up, or everything slides off the screen.
    fn arrange(&self, l: &Look, from: Shown, to: Shown, line_at: (f32, f32), gently: bool) -> Result<()> {
        let halo = HALO * l.scale;
        let (icons_on, line_on) = (to == Shown::Icons, to == Shown::Thin);
        if !gently {
            self.icons.opacity(if icons_on { 1.0 } else { 0.0 });
            self.icons.unscaled();
            self.icons.at(0.0, 0.0);
            self.line.opacity(if line_on { 1.0 } else { 0.0 });
            self.line.at(line_at.0, line_at.1);
            return Ok(());
        }
        let spring: Spring = if to == Shown::Icons { CLOSE } else { THIN };
        // The point on the edge everything grows from.
        let (cx, cy) = match l.edge {
            Edge::Top => (halo + l.icons.w / 2.0, halo),
            Edge::Bottom => (halo + l.icons.w / 2.0, halo + l.icons.h),
            Edge::Left => (halo, halo + l.icons.h / 2.0),
            Edge::Right => (halo + l.icons.w, halo + l.icons.h / 2.0),
        };
        let small = (l.thin.w / l.icons.w, l.thin.h / l.icons.h);
        let part = |k: f32, a: f32, b: f32| ((k - a) / (b - a)).clamp(0.0, 1.0);
        let grow = |to_big: bool, small: f32| move |k: f32| if to_big { small + (1.0 - small) * k } else { 1.0 + (small - 1.0) * k };
        if from == Shown::Icons || to == Shown::Icons {
            let big = to == Shown::Icons;
            self.icons.at(0.0, 0.0);
            self.icons.scale(&spring.shaped(grow(big, small.0)), &spring.shaped(grow(big, small.1)), cx, cy)?;
            self.icons.fade(&spring.shaped(|k| if big { part(k, 0.25, 0.75) } else { 1.0 - part(k, 0.3, 0.8) }))?;
        }
        if from == Shown::Thin || to == Shown::Thin {
            self.line.at(line_at.0, line_at.1);
            self.line.fade(&spring.shaped(|k| if to == Shown::Thin { part(k, 0.4, 0.9) } else { 1.0 - part(k, 0.1, 0.5) }))?;
        }
        Ok(())
    }

    /// Out of sight for as long as the panel covers it.
    pub fn hide(&mut self) {
        self.stage.hide();
        if let Some(l) = &mut self.look {
            l.shown = Shown::Nothing;
        }
    }

    /// While it's dragged: right under the pointer, without a movement of its own.
    pub fn follow(&self, at: Area) {
        if let Some(l) = &self.look {
            let halo = HALO * l.scale;
            self.stage.place((at.x - halo) as i32, (at.y - halo) as i32, (at.w + 2.0 * halo) as i32, (at.h + 2.0 * halo) as i32);
        }
    }
    /// Let go: the next look puts it back on its edge.
    pub fn follow_no_more(&mut self) {
        self.look = None;
    }

    /// Whatever isn't shown needn't be kept.
    pub fn tidy(&mut self) {
        let shown = self.look.as_ref().map_or(Shown::Nothing, |l| l.shown);
        let mut gone = Vec::new();
        if !matches!(shown, Shown::Icons | Shown::Open) {
            for p in self.parts.drain(..).chain(self.ground.take()) {
                self.icons.remove(&p.visual);
                gone.push(p);
            }
        }
        if shown != Shown::Thin {
            if let Some(p) = self.thin.take() {
                self.line.remove(&p.visual);
                gone.push(p);
            }
        }
        if shown == Shown::Nothing {
            self.stage.hide();
        }
        if !gone.is_empty() {
            self.composer.show();
            self.composer.settle();
        }
    }
}

/// An icon as moving pictures inside a group. `at` is where its box starts, in units.
pub fn icon_pictures(stage: &Stage, group: &Group, state: State, at: (f32, f32), size: f32, scale: f32, moving: bool) -> Result<Vec<Picture>> {
    draw::icon_layers(state, at.0, at.1, size, scale, moving)
        .iter()
        .map(|l| {
            let p = stage.picture(&l.bitmap)?;
            let (x, y) = ((l.x * scale).round(), (l.y * scale).round());
            p.at(x, y);
            let (cx, cy) = (l.cx * scale - x, l.cy * scale - y);
            match l.motion {
                Motion::Still => {}
                Motion::Turn(m) => p.turn(m, cx, cy)?,
                Motion::Stretch(m) => p.stretch(m, cx, cy)?,
                Motion::Fade(m) => p.pulse(m)?,
            }
            group.add(&p.visual);
            Ok(p)
        })
        .collect()
}
