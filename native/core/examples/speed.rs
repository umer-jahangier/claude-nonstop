//! How long the drawings take: cargo run --release -p notch-core --example speed

use notch_core::model::{example, Edge, State, Still};
use notch_core::{draw, panel};
use std::time::Instant;

fn main() {
    let clock = Still(1_798_555_020_000);
    let s = example(State::Working, clock.0);
    for scale in [1.0, 1.5, 2.0] {
        let time = |what: &str, f: &dyn Fn()| {
            f();
            let t = Instant::now();
            for _ in 0..5 {
                f();
            }
            println!("{scale}x {what:<14}{:>7.2} ms", t.elapsed().as_secs_f64() * 200.0);
        };
        time("closed", &|| drop(draw::closed(State::Working, Edge::Top, (81.0, 84.0), None, scale)));
        time("its icon", &|| drop(draw::icon_layers(State::Working, 0.0, 0.0, 15.0, scale, true)));
        time("thin", &|| drop(draw::thin(State::Working, Edge::Top, 81.0, scale)));
        time("panel", &|| drop(panel::panel(&s, true, &|_| true, &clock, scale, panel::Body::Black)));
        time("its big icon", &|| drop(draw::icon_layers(State::Working, 0.0, 0.0, 30.0, scale, true)));
        time("its shadow", &|| drop(panel::shadow(Edge::Top, false, 0.5)));
    }
}
