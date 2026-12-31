//! Movement, worked out ahead of time as short cubic pieces that a system compositor can play by
//! itself, so our program sleeps while something moves.

/// From `at` seconds: value = c0 + c1*t + c2*t² + c3*t³, with t counted from `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub at: f64,
    pub c: [f32; 4],
}

/// A movement's pieces, and when it's over.
#[derive(Clone, Debug)]
pub struct Moves {
    pub pieces: Vec<Piece>,
    pub end: f64,
    pub to: f32,
}

impl Moves {
    /// Where it is after so many seconds.
    pub fn at(&self, t: f64) -> f32 {
        let Some(p) = self.pieces.iter().rev().find(|p| p.at <= t).filter(|_| t < self.end) else { return self.to };
        let dt = (t - p.at) as f32;
        p.c[0] + p.c[1] * dt + p.c[2] * dt * dt + p.c[3] * dt * dt * dt
    }
    /// Already there.
    pub fn still(to: f32) -> Moves {
        Moves { pieces: Vec::new(), end: 0.0, to }
    }
}

/// A spring from one value to another: `period` seconds, `damping` 1 for no overshoot.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub period: f32,
    pub damping: f32,
}

pub const OPEN: Spring = Spring { period: 0.42, damping: 0.74 };
pub const CLOSE: Spring = Spring { period: 0.36, damping: 0.70 };
pub const THIN: Spring = Spring { period: 0.36, damping: 1.0 };

impl Spring {
    /// How far along it is after `t` seconds (0 at the start, 1 at rest) and how fast it moves.
    fn at(&self, t: f32) -> (f32, f32) {
        let w = std::f32::consts::TAU / self.period;
        let z = self.damping.min(0.9999);
        let wd = w * (1.0 - z * z).sqrt();
        let e = (-z * w * t).exp();
        let (s, c) = (wd * t).sin_cos();
        (1.0 - e * (c + z * w / wd * s), e * s * (wd + z * z * w * w / wd))
    }
    /// Until it's closer to its end than the eye can see.
    pub fn time(&self) -> f32 {
        let w = std::f32::consts::TAU / self.period;
        // Without overshoot the last bit takes longer.
        (if self.damping > 0.95 { 9.0 / w } else { 6.2 / (self.damping * w) }).max(0.2)
    }
    pub fn moves(&self, from: f32, to: f32) -> Moves {
        self.shaped(|k| from + (to - from) * k)
    }
    /// The spring seen through a function of its progress (an opacity that starts later, say).
    pub fn shaped(&self, f: impl Fn(f32) -> f32) -> Moves {
        const N: usize = 22;
        let time = self.time();
        let dt = time / N as f32;
        let value = |t: f32| f(self.at(t).0);
        let slope = |t: f32| (value(t + 0.0005) - value((t - 0.0005).max(0.0))) / if t < 0.0005 { t + 0.0005 } else { 0.001 };
        let pieces = (0..N)
            .map(|i| {
                let t = i as f32 * dt;
                hermite(t as f64, dt, value(t), value(t + dt), slope(t), slope(t + dt))
            })
            .collect();
        Moves { pieces, end: time as f64, to: f(1.0) }
    }
}

fn hermite(at: f64, dt: f32, v0: f32, v1: f32, s0: f32, s1: f32) -> Piece {
    let d = v1 - v0;
    Piece { at, c: [v0, s0, (3.0 * d / dt - 2.0 * s0 - s1) / dt, (s0 + s1 - 2.0 * d / dt) / (dt * dt)] }
}

/// A movement that repeats for as long as it's shown. It goes in steps, like a clock's hand: the
/// window manager has work to do for each frame that changes, about half a millisecond on an
/// ordinary laptop, so moving on every frame would cost 2.6% of a core. The budget allows 0.5%.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loop {
    /// A full turn in this many seconds.
    Turn { seconds: f32 },
    /// Between `low` and 1 and back, `seconds` each way, starting `ahead` seconds in.
    Swing { low: f32, seconds: f32, ahead: f32 },
}

/// All layers step at the same moments, so four bars cost no more than one.
pub const STEPS_A_SECOND: f32 = 8.0;

impl Loop {
    /// One round, as the design has it, moved to the nearest whole number of steps.
    pub fn period(&self) -> f32 {
        let wanted = match self {
            Loop::Turn { seconds } => *seconds,
            Loop::Swing { seconds, .. } => seconds * 2.0,
        };
        (wanted * STEPS_A_SECOND).round().max(2.0) / STEPS_A_SECOND
    }
    /// Its value at a moment: degrees for a turn, 0 to 1 for a swing.
    pub fn at(&self, t: f32) -> f32 {
        match *self {
            Loop::Turn { seconds } => 360.0 * (t / seconds).fract(),
            Loop::Swing { low, seconds, ahead } => {
                let t = (t + ahead) / seconds;
                let k = if t.rem_euclid(2.0) < 1.0 { t.rem_euclid(2.0) } else { 2.0 - t.rem_euclid(2.0) };
                low + (1.0 - low) * ease_in_out(k)
            }
        }
    }
    /// One round of it: each step's start, and its value until the next.
    pub fn steps(&self) -> Vec<(f64, f32)> {
        let n = (self.period() * STEPS_A_SECOND).round() as usize;
        let whole = match self {
            Loop::Turn { seconds } => *seconds,
            Loop::Swing { seconds, .. } => seconds * 2.0,
        };
        (0..n).map(|i| (i as f64 / STEPS_A_SECOND as f64, self.at(i as f32 * whole / n as f32))).collect()
    }
}

/// CSS's ease-in-out: cubic-bezier(.42, 0, .58, 1).
fn ease_in_out(x: f32) -> f32 {
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..18 {
        let t = (lo + hi) / 2.0;
        let bx = 3.0 * (1.0 - t) * (1.0 - t) * t * 0.42 + 3.0 * (1.0 - t) * t * t * 0.58 + t * t * t;
        if bx < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) / 2.0;
    3.0 * (1.0 - t) * t * t + t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(m: &Moves, t: f64) -> f32 {
        m.at(t)
    }

    #[test]
    fn a_spring_starts_and_ends_where_it_should_and_the_pieces_fit_together() {
        for s in [OPEN, CLOSE, THIN] {
            let m = s.moves(72.0, 372.0);
            assert!((play(&m, 0.0) - 72.0).abs() < 0.01);
            assert!((play(&m, m.end - 0.0001) - 372.0).abs() < 1.2, "{}", play(&m, m.end - 0.0001));
            for p in &m.pieces[1..] {
                assert!((play(&m, p.at - 0.00001) - p.c[0]).abs() < 0.2);
            }
        }
        let most = (0..100).map(|i| play(&OPEN.moves(0.0, 1.0), i as f64 * 0.005)).fold(0.0, f32::max);
        assert!((1.01..1.08).contains(&most), "opening goes a little too far and comes back: {most}");
        assert!((0..100).all(|i| play(&THIN.moves(0.0, 1.0), i as f64 * 0.003) <= 1.001), "the thin line doesn't");
    }

    #[test]
    fn loops_come_round() {
        let t = Loop::Turn { seconds: 1.5 };
        assert_eq!(t.steps().len(), 12);
        assert_eq!(t.steps()[3], (0.375, 90.0));
        // Every loop's steps fall on the same moments.
        for l in [Loop::Swing { low: 0.42, seconds: 0.62, ahead: 0.0 }, Loop::Swing { low: 0.42, seconds: 0.54, ahead: 0.15 }] {
            assert!((l.period() * STEPS_A_SECOND).fract() < 0.001);
        }
        assert!((t.at(0.75) - 180.0).abs() < 0.01);
        let s = Loop::Swing { low: 0.42, seconds: 0.62, ahead: 0.0 };
        assert!((s.at(0.0) - 0.42).abs() < 0.01 && (s.at(0.62) - 1.0).abs() < 0.01 && (s.at(0.31) - 0.71).abs() < 0.01);
    }
}
