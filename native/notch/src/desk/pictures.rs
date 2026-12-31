//! Moving icons as finished pictures, one for each step. Core Animation plays them by itself; on
//! Linux the notch shows the next.

use notch_core::draw;
use notch_core::model::State;
use notch_core::raster::{Bitmap, Canvas};

/// One round of an icon's movement, a picture for each step, and where its corner stands.
#[derive(Clone, PartialEq)]
pub struct Strip {
    pub frames: Vec<Bitmap>,
    pub x: i32,
    pub y: i32,
}

/// `at` is the corner of the icon's box, in units.
pub fn strip(state: State, at: (f32, f32), size: f32, scale: f32, moving: bool) -> Strip {
    let reach = (size * 0.34 * 3.0).ceil() + 1.0;
    let snap = |v: f32| (v * scale).floor() / scale;
    let (left, top) = (snap(at.0 - reach), snap(at.1 - reach));
    let room = (size + 2.0 * reach + 1.0).ceil();
    // How many steps until it looks the same again. Four bars at four speeds never quite do;
    // after eight seconds nobody sees the difference.
    let (n, seconds) = match state {
        _ if !moving => (1, 0.0),
        State::Thinking => (12, 1.5),
        State::Needs => (14, 1.7),
        State::Working => (64, 8.0),
        _ => (1, 0.0),
    };
    let frames = (0..n).map(|i| {
        let mut c = Canvas::new(room, room, scale, left, top);
        draw::icon(&mut c, state, at.0, at.1, size, (n > 1).then_some(i as f32 * seconds / n as f32));
        c.finish()
    });
    Strip { frames: frames.collect(), x: (left * scale).round() as i32, y: (top * scale).round() as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_icons_have_a_picture_for_every_step_and_still_ones_one() {
        assert_eq!(strip(State::Thinking, (0.0, 0.0), 15.0, 1.0, true).frames.len(), 12);
        assert_eq!(strip(State::Thinking, (0.0, 0.0), 15.0, 1.0, false).frames.len(), 1);
        assert_eq!(strip(State::Idle, (0.0, 0.0), 15.0, 2.0, true).frames.len(), 1);
        let s = strip(State::Needs, (24.0, 24.0), 15.0, 1.0, true);
        assert!(s.frames[0] != s.frames[5] && s.x < 24 && s.frames[0].px.iter().any(|p| *p != 0));
    }
}
