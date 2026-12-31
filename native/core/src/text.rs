//! Text in Archivo, at any weight and width, with digits of equal width and kerning.
//!
//! Characters Archivo doesn't have (a name in Cyrillic or Chinese, say) come from a font of the
//! system: the platform gives a function that finds one. It's read when it's needed and let go
//! right after. Scripts that need shaping (Arabic, Hindi) are drawn letter by letter.

use crate::raster::{Canvas, Color, Path, Turn};
use std::sync::OnceLock;
use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
use ttf_parser::gsub::SubstitutionSubtable;
use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag};

static ARCHIVO: &[u8] = include_bytes!("../../design/fonts/Archivo-latin-variable.ttf");

/// Finds a font of the system that has a character: its file, and which font in the file.
pub type FindFont = fn(char) -> Option<(Vec<u8>, u32)>;
static FIND: OnceLock<FindFont> = OnceLock::new();
pub fn use_system_fonts(find: FindFont) {
    let _ = FIND.set(find);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub size: f32,
    pub weight: f32,
    /// CSS's font-stretch, in percent.
    pub stretch: f32,
}

pub const fn style(size: f32, weight: f32, stretch: f32) -> Style {
    Style { size, weight, stretch }
}

struct Glyph {
    outline: Path,
    x: f32,
}

/// A line of text, laid out: glyphs from the line's left end, at this size.
pub struct Line {
    glyphs: Vec<Glyph>,
    pub width: f32,
}

struct Pen {
    path: Path,
    scale: f32,
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(x * self.scale, -y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(x * self.scale, -y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.quad_to(x1 * s, -y1 * s, x * s, -y * s);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.curve_to(x1 * s, -y1 * s, x2 * s, -y2 * s, x * s, -y * s);
    }
    fn close(&mut self) {}
}

fn face(s: Style) -> Face<'static> {
    let mut f = Face::parse(ARCHIVO, 0).expect("Archivo is part of the program");
    f.set_variation(Tag::from_bytes(b"wght"), s.weight.clamp(100.0, 900.0));
    f.set_variation(Tag::from_bytes(b"wdth"), s.stretch.clamp(62.0, 125.0));
    f
}

/// The digit of equal width for a digit (the font's `tnum`), so numbers don't jump about.
fn tabular(f: &Face, g: GlyphId) -> GlyphId {
    let Some(gsub) = f.tables().gsub else { return g };
    for feature in gsub.features {
        if feature.tag != Tag::from_bytes(b"tnum") {
            continue;
        }
        for i in feature.lookup_indices {
            let Some(lookup) = gsub.lookups.get(i) else { continue };
            for n in 0..lookup.subtables.len() {
                if let Some(SubstitutionSubtable::Single(s)) = lookup.subtables.get(n) {
                    match s {
                        ttf_parser::gsub::SingleSubstitution::Format1 { coverage, delta } if coverage.get(g).is_some() => return GlyphId((g.0 as i32 + delta as i32) as u16),
                        ttf_parser::gsub::SingleSubstitution::Format2 { coverage, substitutes } => {
                            if let Some(to) = coverage.get(g).and_then(|k| substitutes.get(k)) {
                                return to;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        break;
    }
    g
}

/// How much closer two letters stand (in font units).
fn kern(f: &Face, a: GlyphId, b: GlyphId) -> i16 {
    let Some(gpos) = f.tables().gpos else { return 0 };
    for feature in gpos.features {
        if feature.tag != Tag::from_bytes(b"kern") {
            continue;
        }
        for i in feature.lookup_indices {
            let Some(lookup) = gpos.lookups.get(i) else { continue };
            for n in 0..lookup.subtables.len() {
                let Some(PositioningSubtable::Pair(p)) = lookup.subtables.get(n) else { continue };
                let found = match p {
                    PairAdjustment::Format1 { coverage, sets } => coverage.get(a).and_then(|k| sets.get(k)).and_then(|s| s.get(b)),
                    PairAdjustment::Format2 { coverage, classes, matrix } => coverage.get(a).and_then(|_| matrix.get((classes.0.get(a), classes.1.get(b)))),
                };
                if let Some((first, _)) = found {
                    return first.x_advance;
                }
            }
        }
        break;
    }
    0
}

pub fn line(text: &str, s: Style) -> Line {
    let f = face(s);
    let scale = s.size / f.units_per_em() as f32;
    let mut out = Line { glyphs: Vec::new(), width: 0.0 };
    let mut before: Option<GlyphId> = None;
    let mut borrowed: Option<(Vec<u8>, u32)> = None;
    for c in text.chars() {
        if let Some(g) = f.glyph_index(c).filter(|g| g.0 != 0) {
            let g = if c.is_ascii_digit() { tabular(&f, g) } else { g };
            if let Some(b) = before {
                out.width += kern(&f, b, g) as f32 * scale;
            }
            let mut pen = Pen { path: Path::new(), scale };
            f.outline_glyph(g, &mut pen);
            out.glyphs.push(Glyph { outline: pen.path, x: out.width });
            out.width += f.glyph_hor_advance(g).unwrap_or(0) as f32 * scale;
            before = Some(g);
            continue;
        }
        before = None;
        // Not in Archivo. The font that had the last such character likely has this one too.
        let has = |b: &Option<(Vec<u8>, u32)>| b.as_ref().and_then(|(d, i)| Face::parse(d, *i).ok()?.glyph_index(c)).is_some();
        if !has(&borrowed) {
            borrowed = FIND.get().and_then(|find| find(c));
        }
        let drawn = borrowed.as_ref().and_then(|(d, i)| {
            let f = Face::parse(d, *i).ok()?;
            let g = f.glyph_index(c)?;
            let scale = s.size / f.units_per_em() as f32;
            let mut pen = Pen { path: Path::new(), scale };
            f.outline_glyph(g, &mut pen);
            Some((pen.path, f.glyph_hor_advance(g).unwrap_or(0) as f32 * scale))
        });
        let (outline, advance) = drawn.unwrap_or((Path::new(), if c.is_control() { 0.0 } else { s.size * 0.5 }));
        out.glyphs.push(Glyph { outline, x: out.width });
        out.width += advance;
    }
    out
}

pub fn width(text: &str, s: Style) -> f32 {
    line(text, s).width
}

/// The text, or as much of its start as fits, with an ellipsis.
pub fn fit(text: &str, s: Style, room: f32) -> String {
    if width(text, s) <= room {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (0..chars.len()).rev() {
        let t = format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        if width(&t, s) <= room {
            return t;
        }
    }
    String::new()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// Draws a line whose box (CSS's line box, `height` high) starts at `top`. Returns its width.
#[allow(clippy::too_many_arguments)]
pub fn draw(c: &mut Canvas, text: &str, s: Style, color: Color, x: f32, top: f32, height: f32, align: Align) -> f32 {
    let l = line(text, s);
    let left = match align {
        Align::Left => x,
        Align::Middle => x - l.width / 2.0,
        Align::Right => x - l.width,
    };
    // As browsers place it: the font's height is centred in the line box, on a whole pixel.
    let (up, down) = (0.878 * s.size, 0.210 * s.size);
    let baseline = top + (height - up - down) / 2.0 + up;
    let baseline = (baseline * c.scale).round() / c.scale;
    for g in &l.glyphs {
        c.fill(&g.outline.turned(Turn::at(left + g.x, baseline)), color);
    }
    l.width
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_all_as_wide_as_each_other() {
        let s = style(12.0, 680.0, 88.0);
        let one = width("1", s);
        for d in "0234567890".chars() {
            assert!((width(&d.to_string(), s) - one).abs() < 0.01, "{d}");
        }
    }

    #[test]
    fn weight_and_width_change_the_text() {
        assert!(width("Main account", style(18.0, 680.0, 104.0)) > width("Main account", style(18.0, 400.0, 86.0)) * 1.1);
        assert!(width("AV", style(100.0, 600.0, 100.0)) < width("A", style(100.0, 600.0, 100.0)) + width("V", style(100.0, 600.0, 100.0)), "kerned");
    }

    #[test]
    fn long_text_ends_with_an_ellipsis_and_fits() {
        let s = style(13.0, 640.0, 100.0);
        let t = fit("Client with a rather long name", s, 90.0);
        assert!(t.ends_with('…') && width(&t, s) <= 90.0, "{t}");
        assert_eq!(fit("Work", s, 90.0), "Work");
        assert_eq!(fit("Work", s, 1.0), "");
    }

    #[test]
    fn characters_archivo_does_not_have_never_stop_it() {
        assert!(width("Проект 项目 🙂\u{0}", style(13.0, 600.0, 100.0)) > 10.0);
    }
}
