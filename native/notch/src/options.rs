//! What the program was asked for on its command line. Secrets never come this way.

use notch_core::model::{Edge, Look, Over, State};

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// Shows made-up data, without a gateway: all states in turn, or only this one.
    pub demo: Option<Option<State>>,
    pub edge: Option<Edge>,
    pub thin: bool,
    pub numbers: bool,
    pub over: Option<Over>,
    /// Draws for another scaling than the screen's, to see how it looks there.
    pub scale: Option<f32>,
    /// Opens the panel at the start.
    pub open: bool,
    /// The taskbar widget: which look, on the left side, or as a tray icon. Without the notch.
    pub widget: Option<Look>,
    pub left: bool,
    pub tray: bool,
    pub no_notch: bool,
    /// Drawn for a light taskbar, whatever this one is.
    pub light: bool,
    /// Another window class to take for the taskbar: for tests, which bring their own.
    pub bar: Option<String>,
    /// Asks the one that's running to end.
    pub quit: bool,
    /// Ends the one that's running and takes its place: after an update.
    pub replace: bool,
    pub version: bool,
}

impl Options {
    pub fn read(args: impl Iterator<Item = String>) -> Result<Options, String> {
        let mut o = Options::default();
        let mut args = args.peekable();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--demo" => {
                    let state = args.peek().filter(|s| !s.starts_with("--")).map(|s| State::named(s));
                    if state.is_some() {
                        args.next();
                    }
                    o.demo = Some(state);
                }
                "--edge" => {
                    o.edge = Some(match args.next().as_deref() {
                        Some("top") => Edge::Top,
                        Some("left") => Edge::Left,
                        Some("right") => Edge::Right,
                        Some("bottom") => Edge::Bottom,
                        _ => return Err("--edge is top, left, right or bottom".into()),
                    });
                }
                "--over" => {
                    o.over = Some(match args.next().as_deref() {
                        Some("shrink") => Over::Shrink,
                        Some("stay") => Over::Stay,
                        Some("hide") => Over::Hide,
                        _ => return Err("--over is shrink, stay or hide".into()),
                    });
                }
                "--scale" => o.scale = Some(args.next().and_then(|s| s.parse().ok()).filter(|s| (0.5..=4.0).contains(s)).ok_or("--scale is a number like 1.5")?),
                "--widget" => {
                    o.widget = Some(match args.next().as_deref() {
                        Some("duo") => Look::Duo,
                        Some("all") => Look::All,
                        Some("one") => Look::One,
                        _ => return Err("--widget is duo, all or one".into()),
                    });
                }
                "--bar" => o.bar = Some(args.next().ok_or("--bar is a window class")?),
                "--left" => o.left = true,
                "--tray" => o.tray = true,
                "--light" => o.light = true,
                "--no-notch" => o.no_notch = true,
                "--thin" => o.thin = true,
                "--numbers" => o.numbers = true,
                "--open" => o.open = true,
                "--quit" => o.quit = true,
                "--replace" => o.replace = true,
                "--version" => o.version = true,
                other => return Err(format!("{other} isn't something it knows")),
            }
        }
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_options() {
        let read = |s: &str| Options::read(s.split_whitespace().map(str::to_string));
        assert_eq!(read("").unwrap(), Options::default());
        assert_eq!(read("--demo").unwrap().demo, Some(None));
        let o = read("--demo needs --edge left --numbers").unwrap();
        assert_eq!((o.demo, o.edge, o.numbers), (Some(Some(State::Needs)), Some(Edge::Left), true));
        let o = read("--demo --no-notch --widget all --left --light").unwrap();
        assert_eq!((o.widget, o.left, o.light, o.no_notch, o.tray), (Some(Look::All), true, true, true, false));
        assert!(read("--token x").is_err());
    }
}
