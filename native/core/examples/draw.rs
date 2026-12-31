//! Draws the notch's pictures without a screen, to compare with native/design/screens:
//! draw <folder> [scale]. Each picture is written as PAM, which most tools read.

use notch_core::draw::{self, HALO};
use notch_core::panel;
use notch_core::model::{example, Edge, Look, Still, WidgetSettings, STATES};
use notch_core::raster::{Bitmap, Canvas};
use notch_core::widget::{self, View};
use std::io::Write;

fn save(dir: &str, name: &str, b: &Bitmap) {
    let mut f = std::fs::File::create(format!("{dir}/{name}.pam")).unwrap();
    write!(f, "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", b.w, b.h).unwrap();
    let bytes: Vec<u8> = b
        .px
        .iter()
        .flat_map(|p| {
            let a = p >> 24;
            let un = |v: u32| ((v & 255) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            [un(p >> 16), un(p >> 8), un(*p), a as u8]
        })
        .collect();
    f.write_all(&bytes).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().map_or("target/pictures", |s| s.as_str());
    let scale: f32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(dir).unwrap();
    let clock = Still(1_798_555_020_000);
    for state in STATES {
        let s = example(state, clock.0);
        let name = state.name();
        for edge in [Edge::Top, Edge::Left, Edge::Right, Edge::Bottom] {
            for numbers in [false, true] {
                let number = numbers.then(|| s.number(&clock));
                let ground = draw::closed(state, edge, s.left(), number.as_deref(), scale);
                let (w, h) = draw::closed_size(edge, false, numbers);
                let (i, _, _) = draw::closed_places(edge, number.as_deref());
                // Flattened: the ground, and the icon as it stands on top.
                let mut top = Canvas::new(w + 2.0 * HALO, h + 2.0 * HALO, scale, -HALO, -HALO);
                draw::icon(&mut top, state, i.0, i.1, 15.0, Some(0.2));
                save(dir, &format!("closed-{name}-{}{}", edge.name(), if numbers { "-n" } else { "" }), &flat(ground, top.finish()));
            }
            save(dir, &format!("thin-{name}-{}", edge.name()), &draw::thin(state, edge, s.left().0.max(1.0), scale));
        }
        let shown = panel::panel(&s, true, &|_| true, &clock, scale, panel::Body::Black);
        let mut top = Canvas::new(panel::W, panel::H, scale, 0.0, 0.0);
        top.fill(&panel::shape(Edge::Top), notch_core::raster::Color::hex(0));
        let mut icons = Canvas::new(panel::W, panel::H, scale, 0.0, 0.0);
        for i in &shown.icons {
            draw::icon(&mut icons, i.state, i.x, i.y, i.size, None);
        }
        save(dir, &format!("panel-{name}"), &flat(flat(top.finish(), shown.bitmap), icons.finish()));
        for (look, called) in [(Look::Duo, "duo"), (Look::All, "all"), (Look::One, "one")] {
            for numbers in [false, true] {
                for plate in [false, true] {
                    let v = View::of(&s, true, &WidgetSettings { look, numbers, ..Default::default() }, plate, &clock);
                    let mut top = Canvas::new(v.width() + 2.0 * widget::HALO, widget::H + 2.0 * widget::HALO, scale, -widget::HALO, -widget::HALO);
                    if let Some((x, y, size)) = v.icon() {
                        draw::icon(&mut top, state, x, y, size, Some(0.2));
                    }
                    save(dir, &format!("widget-{name}-{called}{}{}", if numbers { "-n" } else { "" }, if plate { "-light" } else { "" }), &flat(v.picture(scale), top.finish()));
                }
            }
        }
        for px in [16, 20, 24, 32] {
            save(dir, &format!("tray-{name}-{px}"), &widget::tray(state, 81.0, false, px));
            save(dir, &format!("tray-{name}-{px}-light"), &widget::tray(state, 81.0, true, px));
        }
        let mut big = Canvas::new(180.0, 180.0, scale, 0.0, 0.0);
        draw::ring(&mut big, 40.0, 40.0, 100.0, draw::Ring::Now(state), s.left().0, Some(s.left().1));
        draw::icon(&mut big, state, 75.0, 75.0, 30.0, Some(0.2));
        save(dir, &format!("ring-{name}"), &big.finish());
    }
}

fn flat(mut a: Bitmap, b: Bitmap) -> Bitmap {
    for (d, s) in a.px.iter_mut().zip(&b.px) {
        let keep = 255 - (s >> 24);
        let ch = |sh: u32| ((s >> sh) & 255) + ((*d >> sh) & 255) * keep / 255;
        *d = ch(24).min(255) << 24 | ch(16).min(255) << 16 | ch(8).min(255) << 8 | ch(0).min(255);
    }
    a
}
