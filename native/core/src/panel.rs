//! The open panel: what it says for a snapshot, where everything stands, and its drawing. The
//! platform shows the bitmap, puts the moving icons on it, and tells which element was used.

use crate::draw::{self, Ring, SOFT, WHITE};
use crate::model::{self, ago, lasting, time, when, Clock, Line, Session, Snapshot, State, Status};
use crate::raster::{Bitmap, Canvas, Color, Path, Turn};
use crate::text::{self, style, Align, Style};

pub const W: f32 = 372.0;
pub const H: f32 = 440.0;
pub const ORANGE: Color = Color::hex(0xFF7A1A);
const LINK: Color = Color::hex(0xFF9A4D);
const LEFT: f32 = 24.0;
const RIGHT: f32 = W - 24.0;

/// Something in the panel that can be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Brings this session's window to the front.
    Show(String),
    /// Uses this line from now on.
    Use(String),
    /// Lets claude-nonstop choose again, or keeps the line in use.
    Automatic(bool),
    Check,
    OpenApp,
    /// Starts the gateway, when it isn't running.
    Start,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Switch,
    Link,
    /// Only read out, not used.
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub action: Option<Action>,
    pub role: Role,
    /// What a screen reader says.
    pub name: String,
    /// For a switch, or the line in use.
    pub on: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The corners of the light under the pointer.
    pub round: f32,
}

/// An icon that moves, on top of the panel's bitmap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconSpot {
    pub state: State,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

pub struct Panel {
    pub bitmap: Bitmap,
    pub icons: Vec<IconSpot>,
    pub elements: Vec<Element>,
}

const ICONS: [&str; 5] = [
    "M12 3.300a4.700 4.700 0 1 0 .01 0zM3.600 20.700a8.400 7.200 0 0 1 16.800 0z",
    "M8.500 6V5a2.500 2.500 0 0 1 2.500-2.500h2A2.500 2.500 0 0 1 15.500 5v1H19a2.500 2.500 0 0 1 2.500 2.500v9A2.500 2.500 0 0 1 19 20H5a2.500 2.500 0 0 1-2.500-2.500v-9A2.500 2.500 0 0 1 5 6zM10.700 6h2.600V5a.3.3 0 0 0-.3-.3h-2a.3.3 0 0 0-.3.3z",
    "M8.200 5.500l1.300-1.900a1.500 1.500 0 0 1 1.200-.6h2.600a1.500 1.500 0 0 1 1.200.6l1.300 1.900H19A2.500 2.500 0 0 1 21.500 8v9.500A2.500 2.500 0 0 1 19 20H5a2.500 2.500 0 0 1-2.500-2.500V8A2.500 2.500 0 0 1 5 5.500zM12 8.700a3.900 3.900 0 1 0 .01 0z",
    "M13.600 1.800L4.400 13.200a.9.9 0 0 0 .7 1.500h5.300l-1.100 7.100a.6.6 0 0 0 1.100.5l9.200-11.500a.9.9 0 0 0-.7-1.500h-5.300l1.100-7a.6.6 0 0 0-1.100-.5z",
    "M7.700 7a5 5 0 1 0 4.700 6.700h2.900v2.600h2.900v-2.600H22v-3.400h-9.600A5 5 0 0 0 7.700 7zM7.700 10.300a1.700 1.700 0 1 1-.01 0z",
];
/// Accounts take turns with the first four pictures, a key has its own.
fn picture(s: &Snapshot, line: &Line) -> &'static str {
    if line.key {
        return ICONS[4];
    }
    let n = s.lines.iter().filter(|l| !l.key).position(|l| l.id == line.id).unwrap_or(0);
    ICONS[if n < 4 { n } else { 1 + (n - 4) % 3 }]
}

const TEXT: Style = style(13.0, 400.0, 100.0);
const fn bold(weight: f32) -> Style {
    style(13.0, weight, 100.0)
}
const ROW: f32 = 16.25;

/// The five lines the panel has room for: the one in use, the next, then in order.
pub fn shown_lines(s: &Snapshot) -> Vec<&Line> {
    let first = [s.line.as_ref(), s.next.as_ref()];
    if s.lines.len() <= 5 {
        return s.lines.iter().collect();
    }
    let lead: Vec<&Line> = first.iter().flatten().filter_map(|id| s.lines.iter().find(|l| l.id == **id)).collect();
    let rest = s.lines.iter().filter(|l| !lead.iter().any(|f| f.id == l.id));
    lead.iter().copied().chain(rest).take(5).collect()
}

/// How the line in use will do until it resets.
pub fn outlook(l: &Line, clock: &dyn Clock) -> (String, String) {
    const FIVE_HOURS: f64 = 5.0 * 3_600_000.0;
    let now = clock.now();
    let Some(resets) = l.session_resets.filter(|t| *t > now) else {
        return match l.session {
            Some(v) if v >= 99.5 => ("Nothing used yet".into(), String::new()),
            _ => (String::new(), String::new()),
        };
    };
    let left = l.session.unwrap_or(100.0) as f64;
    let used = 100.0 - left;
    let gone = (FIVE_HOURS - (resets - now) as f64).max(60_000.0);
    let note = if used < 0.5 {
        "Nothing used yet".to_string()
    } else if gone < FIVE_HOURS / 10.0 {
        // Too early for a pace: a busy first minute says nothing about five hours.
        String::new()
    } else if used / gone * FIVE_HOURS <= 100.0 {
        "Will last at this pace".to_string()
    } else {
        format!("Lasts until about {}", time(clock.local(now + (left / used * gone) as i64)))
    };
    (format!("Resets in {}", lasting(resets - now)), note)
}

struct Page<'a> {
    c: Canvas,
    icons: Vec<IconSpot>,
    elements: Vec<Element>,
    clock: &'a dyn Clock,
}

impl Page<'_> {
    #[allow(clippy::too_many_arguments)] // where and how, spelled out at each call
    fn text(&mut self, t: &str, s: Style, color: Color, x: f32, top: f32, height: f32, align: Align) -> f32 {
        text::draw(&mut self.c, t, s, color, x, top, height, align)
    }
    fn rule(&mut self, y: f32) {
        // One pixel, on a whole one.
        let px = 1.0 / self.c.scale;
        let mut p = Path::new();
        p.round_rect(LEFT, (y * self.c.scale).round() * px, RIGHT - LEFT, (self.c.scale).round().max(1.0) * px, 0.0);
        self.c.fill(&p, WHITE.alpha(0.14));
    }
    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        let mut p = Path::new();
        p.round_rect(x, y, w, h, r);
        self.c.fill(&p, color);
    }
    fn button(&mut self, label: &str, name: String, action: Action, right: f32, y: f32, orange: bool) -> f32 {
        let w = text::width(label, bold(640.0)) + 22.0;
        let x = right - w;
        self.round(x, y, w, 28.0, 8.0, if orange { ORANGE } else { WHITE.alpha(0.14) });
        self.text(label, bold(640.0), if orange { Color::hex(0) } else { WHITE }, x + 11.0, y, 28.0, Align::Left);
        self.elements.push(Element { action: Some(action), role: Role::Button, name, on: false, x, y, w, h: 28.0, round: 8.0 });
        x
    }
    fn say(&mut self, name: String, x: f32, y: f32, w: f32, h: f32) {
        self.elements.push(Element { action: None, role: Role::Text, name, on: false, x, y, w, h, round: 0.0 });
    }
    /// A line of text cut to a width, and never over what stands to its right.
    #[allow(clippy::too_many_arguments)]
    fn fitted(&mut self, t: &str, s: Style, color: Color, x: f32, y: f32, h: f32, room: f32) -> f32 {
        let t = text::fit(t, s, room);
        self.text(&t, s, color, x, y, h, Align::Left)
    }
}

/// What the panel is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// The notch's: the platform brings the shape.
    Black,
    /// The widget's: the desktop shows through, and it has an edge of light.
    Glass,
    /// The same where Windows blurs nothing: dark, so that everything stays readable.
    Solid,
}

/// The glass over the blurred desktop, and what takes its place where nothing can be blurred.
const GLASS: Color = Color::hex(0x090605).alpha(0.76);
const SOLID: Color = Color::hex(0x120D0B);
/// The glass panel's corners.
pub const ROUND: f32 = 24.0;

/// What the panel shows. `connected` false: the gateway doesn't answer.
pub fn panel(s: &Snapshot, connected: bool, can_show: &dyn Fn(&Session) -> bool, clock: &dyn Clock, scale: f32, body: Body) -> Panel {
    let mut p = Page { c: Canvas::new(W, H, scale, 0.0, 0.0), icons: Vec::new(), elements: Vec::new(), clock };
    if body != Body::Black {
        let tint = if body == Body::Glass { GLASS } else { SOLID };
        // One pixel of light inside the edge.
        let px = scale.round().max(1.0) / scale;
        let mut inside = Path::new();
        inside.round_rect(px, px, W - 2.0 * px, H - 2.0 * px, ROUND - px);
        p.c.fill(&frame(ROUND), tint);
        p.c.fill(&frame(ROUND), WHITE.alpha(0.16));
        p.c.cut(&inside);
        p.c.fill(&inside, tint);
    }
    if !connected {
        message(&mut p, State::Offline, "Not running", "claude-nonstop isn't answering.", "Start it again, or restart your computer.", Some(("Start", Action::Start)));
    } else if s.lines.is_empty() || s.current().is_none() {
        let (title, text) = if s.lines.is_empty() { ("No accounts yet", "Add your first account or API key.") } else { ("Everything is off", "Switch an account or key on.") };
        message(&mut p, State::Idle, title, text, "It takes a minute in the app.", Some(("Open app", Action::OpenApp)));
    } else {
        now_block(&mut p, s);
        sessions_block(&mut p, s, can_show);
        accounts_block(&mut p, s);
        actions_block(&mut p, s);
    }
    Panel { bitmap: p.c.finish(), icons: p.icons, elements: p.elements }
}

/// For when there's nothing to show yet: one icon, two lines and one button.
fn message(p: &mut Page, state: State, title: &str, text: &str, more: &str, button: Option<(&str, Action)>) {
    draw::ring(&mut p.c, W / 2.0 - 50.0, 84.0, 100.0, Ring::Gone, 0.0, None);
    p.icons.push(IconSpot { state, x: W / 2.0 - 15.0, y: 119.0, size: 30.0 });
    let title_style = style(18.0, 680.0, 104.0);
    p.text(title, title_style, WHITE, W / 2.0, 206.0, 22.0, Align::Middle);
    p.text(text, TEXT, SOFT, W / 2.0, 236.0, ROW, Align::Middle);
    p.text(more, TEXT, SOFT, W / 2.0, 254.0, ROW, Align::Middle);
    p.say(format!("{title}. {text} {more}"), LEFT, 206.0, RIGHT - LEFT, 66.0);
    if let Some((label, action)) = button {
        let w = text::width(label, bold(640.0)) + 22.0;
        p.button(label, label.into(), action, W / 2.0 + w / 2.0, 292.0, true);
    }
}

fn now_block(p: &mut Page, s: &Snapshot) {
    let l = s.current().expect("checked by the caller");
    let state = s.state;
    let limit = state == State::Limit;
    let (session, week) = s.left();
    let has_week = l.key || l.week.is_some() || limit;
    // Signed out: there's nothing left to show of it.
    let out = l.status == Status::SignIn;
    let kind = if out { Ring::Gone } else { Ring::Now(state) };
    draw::ring(&mut p.c, LEFT, 18.0, 100.0, kind, session, if out { None } else if has_week { Some(week) } else { Some(session) });
    p.icons.push(IconSpot { state, x: LEFT + 35.0, y: 18.0 + 35.0, size: 30.0 });
    // Name and state, on one baseline.
    let (x, top) = (144.0, 28.95);
    let word = if s.connection.is_some() { "Offline" } else { state.word() };
    let word_w = text::width(word, bold(640.0));
    let name_style = style(18.0, 680.0, 104.0);
    let name = text::fit(&l.name, name_style, RIGHT - x - word_w - 8.0);
    p.text(&name, name_style, WHITE, x, top, 21.6, Align::Left);
    // 13 px text on the baseline of 18 px text.
    p.text(word, bold(640.0), state.ink(), RIGHT, top + 1.68, 21.6, Align::Right);
    // Two rows of numbers.
    let percent = |v: Option<f32>| v.map_or_else(|| "–".to_string(), |v| format!("{}%", v.round()));
    let resets = |t: Option<i64>| t.filter(|t| *t > p.clock.now()).map_or_else(String::new, |t| format!("resets {}", when(p.clock, t)));
    let rows: [(Color, String, String, String); 2] = if out {
        [(state.ink(), "Signed out".into(), String::new(), String::new()), (state.rings().1, String::new(), "Sign in again in the app".into(), String::new())]
    } else if l.key {
        let bad = l.status == Status::Out;
        [
            (state.ink(), if bad { "Key".into() } else { "Credit".into() }, if bad { "can't be used".into() } else { "pay as you go".into() }, String::new()),
            (state.rings().1, "No".into(), "session or week limit".into(), String::new()),
        ]
    } else {
        [
            (state.ink(), if limit { "0%".into() } else { percent(l.session) }, "session".into(), if limit { l.back.map_or_else(String::new, |t| format!("resets {}", when(p.clock, t))) } else { resets(l.session_resets) }),
            (state.rings().1, percent(l.week), "week".into(), resets(l.week_resets)),
        ]
    };
    for (i, (color, big, small, right)) in rows.iter().enumerate() {
        let y = 60.55 + i as f32 * 27.75;
        let mut dot = Path::new();
        dot.circle(x + 4.0, y + 9.375, 4.0);
        p.c.fill(&dot, *color);
        let w = p.text(big, style(15.0, 680.0, 100.0), WHITE, x + 16.0, y, 18.75, Align::Left);
        // The smaller word stands on the number's baseline.
        p.text(small, TEXT, WHITE, x + 16.0 + if big.is_empty() { 0.0 } else { w + 3.0 }, y + 0.668, 18.75, Align::Left);
        p.text(right, style(12.0, 400.0, 100.0), SOFT, RIGHT, y, 18.75, Align::Right);
    }
    // How it goes on.
    let main_back = s.lines.iter().filter(|o| o.id != l.id).filter_map(|o| Some((o.back?, o.short()))).min();
    let (a, b) = if let Some(text) = &s.connection {
        (text.clone(), String::new())
    } else if limit {
        let back = s.lines.iter().filter_map(|l| l.back).min();
        (back.map_or_else(|| "Every line is out".into(), |t| format!("Back in {}", lasting(t - p.clock.now()))), if back.is_some() { "Continues by itself".into() } else { "Add credit or an account".into() })
    } else if out {
        (if s.next.is_some() { "Another account takes over".into() } else { "Nothing else can take over".into() }, String::new())
    } else if l.key {
        ("Never resets".into(), main_back.map_or_else(String::new, |(t, name)| format!("{name} is back at {}", when(p.clock, t))))
    } else {
        outlook(l, p.clock)
    };
    let y = 131.06;
    let aw = p.text(&a, bold(620.0), WHITE, LEFT, y, ROW, Align::Left);
    let b = text::fit(&b, TEXT, RIGHT - LEFT - aw - 10.0);
    p.text(&b, TEXT, SOFT, RIGHT, y, ROW, Align::Right);
    let spoken = rows.iter().map(|r| format!("{} {} {}", r.1, r.2, r.3).trim().to_string()).collect::<Vec<_>>().join(", ");
    p.say(format!("{}, {word}. {spoken}. {a}. {b}", l.name).trim_end_matches([' ', '.']).to_string(), LEFT, 18.0, RIGHT - LEFT, 130.0);
}

fn sessions_block(p: &mut Page, s: &Snapshot, can_show: &dyn Fn(&Session) -> bool) {
    p.rule(160.37);
    let row = |i: usize| 166.37 + i as f32 * 38.0;
    if s.sessions.is_empty() {
        p.text("No sessions right now", TEXT, SOFT, LEFT, row(0) + 19.0, 38.0, Align::Left);
        p.say("No sessions right now".into(), LEFT, row(0), RIGHT - LEFT, 76.0);
        return;
    }
    let more = s.sessions.len() > 2;
    for (i, x) in s.sessions.iter().take(if more { 1 } else { 2 }).enumerate() {
        let y = row(i);
        p.icons.push(IconSpot { state: x.state, x: LEFT, y: y + 12.0, size: 14.0 });
        let detail = x.detail.clone().unwrap_or_else(|| match x.state {
            State::Idle => {
                let long = p.clock.now() - x.at;
                if long < 60_000 { "Finished just now".into() } else { format!("Finished {}", ago(long)) }
            }
            state => state.word().to_string(),
        });
        let mut right = RIGHT;
        if can_show(x) {
            right = p.button("Show", format!("Show {}", x.name), Action::Show(x.id.clone()), RIGHT, y + 5.0, x.state == State::Needs) - 10.0;
        }
        let w = p.fitted(&x.name, bold(640.0), WHITE, 48.0, y, 38.0, 130.0);
        p.fitted(&detail, TEXT, SOFT, 48.0 + w + 10.0, y, 38.0, right - 58.0 - w);
        p.say(format!("{}: {detail}", x.name), LEFT, y, right - LEFT, 38.0);
    }
    if more {
        let y = row(1);
        let label = format!("{} more in the app", s.sessions.len() - 1);
        p.text(&label, TEXT, SOFT, 48.0, y, 38.0, Align::Left);
        p.button("Open", label, Action::OpenApp, RIGHT, y + 5.0, false);
    }
}

fn accounts_block(p: &mut Page, s: &Snapshot) {
    p.rule(255.43);
    p.text("Accounts", bold(640.0), WHITE, LEFT, 266.43, ROW, Align::Left);
    let next = match (s.state, s.upcoming()) {
        (State::Limit, _) => "Every line is out".to_string(),
        (_, Some(n)) => format!("Next: {}", n.name),
        _ => "Nothing to switch to".to_string(),
    };
    let next = text::fit(&next, TEXT, 220.0);
    p.text(&next, TEXT, SOFT, RIGHT, 266.43, ROW, Align::Right);
    p.say(format!("Accounts. {next}"), LEFT, 266.43, RIGHT - LEFT, ROW);
    let (y, w) = (286.68, 67.2);
    for (i, l) in shown_lines(s).into_iter().enumerate() {
        let x = 14.0 + i as f32 * (w + 2.0);
        let active = s.line.as_deref() == Some(&l.id);
        if active {
            p.round(x, y, w, 91.25, 12.0, WHITE.alpha(0.13));
        }
        let (session, week) = l.left();
        let level = session.min(week);
        let kind = match l.status {
            Status::SignIn | Status::Off => Ring::Gone,
            Status::Out => Ring::Limit,
            _ if active => Ring::Now(s.state),
            _ => Ring::Ready,
        };
        let ring_x = x + (w - 38.0) / 2.0;
        draw::ring(&mut p.c, ring_x, y + 8.0, 38.0, kind, level, None);
        let ink = match kind {
            Ring::Gone | Ring::Limit => Color::hex(0x8A837C),
            Ring::Ready => Color::hex(0xD8D0C9),
            Ring::Now(State::Limit) => Color::hex(0x8A837C),
            Ring::Now(_) => WHITE,
        };
        // The picture is 44% of the ring, in its middle.
        let k = 38.0 * 0.44 / 24.0;
        p.c.fill(&Path::svg(picture(s, l)).turned(Turn::scale(k).then(Turn::at(ring_x + 38.0 * 0.28, y + 8.0 + 38.0 * 0.28))), ink);
        let mid = x + w / 2.0;
        // Two called "Lab 1" and "Lab 2" keep their whole names.
        let short = l.short();
        let short = if s.lines.iter().any(|o| o.id != l.id && o.short() == short) { l.name.clone() } else { short };
        let name = text::fit(&short, style(13.0, 620.0, 90.0), w - 4.0);
        p.text(&name, style(13.0, 620.0, 90.0), WHITE, mid, y + 53.0, ROW, Align::Middle);
        let (value, color) = match l.status {
            Status::SignIn => ("Sign in".to_string(), LINK),
            Status::Off => ("Off".to_string(), SOFT),
            Status::Out => (l.back.map_or_else(|| out_word(l).to_string(), |t| brief(p.clock, t)), if active { WHITE } else { SOFT }),
            _ if l.key => ("Ready".to_string(), if active { WHITE } else { SOFT }),
            _ if l.session.is_none() && l.week.is_none() => ("Ready".to_string(), if active { WHITE } else { SOFT }),
            _ => (format!("{}%", level.round()), if active { WHITE } else { SOFT }),
        };
        let small = style(12.0, 400.0, 86.0);
        p.text(&text::fit(&value, small, w - 2.0), small, color, mid, y + 70.25, 15.0, Align::Middle);
        let name = match l.status {
            Status::SignIn => format!("Sign in to {}", l.name),
            Status::Off => format!("Use {}, which is switched off", l.name),
            Status::Out => l.back.map_or_else(|| l.problem.clone().unwrap_or_else(|| format!("{} is out", l.name)), |t| format!("{} is out until {}", l.name, when(p.clock, t))),
            _ if active => format!("{}, in use, {value}", l.name),
            _ => format!("Use {}, {value}", l.name),
        };
        // Signing in needs the app; a line that's out can still be picked for later.
        let action = if l.status == Status::SignIn { Action::OpenApp } else { Action::Use(l.id.clone()) };
        p.elements.push(Element { action: Some(action), role: Role::Button, name, on: active, x, y, w, h: 91.25, round: 12.0 });
    }
}

/// When a line is back, for the little room under its ring: "3:50 PM" within a day, "Thu 3 PM"
/// in the next days, "Jan 8" later.
fn brief(clock: &dyn Clock, ms: i64) -> String {
    if ms - clock.now() < 86_400_000 {
        return time(clock.local(ms));
    }
    let t = when(clock, ms);
    // "Thu 3:50 PM": the hour is near enough.
    match (t.split_once(':'), t.rsplit_once(' ')) {
        (Some((day_and_hour, _)), Some((_, half))) => format!("{day_and_hour} {half}"),
        _ => t,
    }
}

fn out_word(l: &Line) -> &'static str {
    let p = l.problem.as_deref().unwrap_or("");
    if p.contains("credit") {
        "No credit"
    } else if p.contains("accept") {
        "Not valid"
    } else {
        "At limit"
    }
}

fn actions_block(p: &mut Page, s: &Snapshot) {
    p.rule(391.0);
    let (y, h) = (396.0, 38.0);
    // The switch: on means claude-nonstop picks the line.
    p.round(LEFT, y + 9.0, 34.0, 20.0, 10.0, if s.automatic { ORANGE } else { Color::hex(0x4A4440) });
    let mut knob = Path::new();
    knob.circle(if s.automatic { LEFT + 24.0 } else { LEFT + 10.0 }, y + 19.0, 7.0);
    p.c.fill(&knob, WHITE);
    let w = p.text("Switch for me", bold(600.0), WHITE, LEFT + 43.0, y, h, Align::Left);
    p.elements.push(Element { action: Some(Action::Automatic(!s.automatic)), role: Role::Switch, name: "Switch for me".into(), on: s.automatic, x: LEFT - 6.0, y, w: 49.0 + w + 4.0, h, round: 8.0 });
    // Open app, with its arrow.
    let open = text::width("Open app", bold(600.0));
    let x = RIGHT - 18.0 - open;
    p.text("Open app", bold(600.0), WHITE, x, y, h, Align::Left);
    stroke(&mut p.c, &[&[(5.0, 3.0), (13.0, 3.0), (13.0, 11.0)], &[(13.0, 3.0), (3.0, 13.0)]], 2.2, 12.0 / 16.0, RIGHT - 12.0, y + 13.0, WHITE);
    p.elements.push(Element { action: Some(Action::OpenApp), role: Role::Link, name: "Open app".into(), on: false, x: x - 7.0, y, w: RIGHT - x + 13.0, h, round: 8.0 });
    // When it was checked, and doing it again.
    let checked = if s.checking { "Checking…".to_string() } else { s.checked.map_or_else(|| "Check now".into(), |t| { let a = ago(p.clock.now() - t); a[..1].to_uppercase() + &a[1..] }) };
    let cw = text::width(&checked, TEXT);
    let cx = x - 14.0 - cw;
    p.text(&checked, TEXT, SOFT, cx, y, h, Align::Left);
    refresh(&mut p.c, cx - 19.0, y + 12.5, SOFT);
    p.elements.push(Element { action: Some(Action::Check), role: Role::Button, name: format!("Check every account now. {}", if s.checking { "Checking".into() } else { s.checked.map_or_else(|| "Never checked".into(), |t| format!("Checked {}", ago(p.clock.now() - t))) }), on: false, x: cx - 25.0, y, w: cw + 31.0, h, round: 8.0 });
}

/// Lines of a width with flat ends and sharp corners, in a 16-unit box.
fn stroke(c: &mut Canvas, lines: &[&[(f32, f32)]], width: f32, k: f32, x: f32, y: f32, color: Color) {
    let mut p = Path::new();
    for l in lines {
        for (i, w) in l.windows(2).enumerate() {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            let long = (x1 - x0).hypot(y1 - y0);
            let (dx, dy) = ((x1 - x0) / long * width / 2.0, (y1 - y0) / long * width / 2.0);
            // At a corner both pieces reach half a width further, which makes it sharp.
            let (a, b) = (if i > 0 { 1.0 } else { 0.0 }, if i + 2 < l.len() { 1.0 } else { 0.0 });
            let (x0, y0, x1, y1) = (x0 - dx * a, y0 - dy * a, x1 + dx * b, y1 + dy * b);
            p.move_to(x0 - dy, y0 + dx);
            p.line_to(x0 + dy, y0 - dx);
            p.line_to(x1 + dy, y1 - dx);
            p.line_to(x1 - dy, y1 + dx);
        }
    }
    c.fill(&p.turned(Turn::scale(k).then(Turn::at(x, y))), color);
}

/// The arrow that goes round: M13.5 8a5.5 5.5 0 1 1-1.7-4 M13.5 1.5v3h-3, 2 wide with round ends.
fn refresh(c: &mut Canvas, x: f32, y: f32, color: Color) {
    let k = 13.0 / 16.0;
    let mut p = Path::new();
    // From the right (a quarter turn), clockwise, nearly all the way round.
    p.ring(8.0, 8.0, 5.5, 2.0, 0.25, 0.871, true);
    c.fill(&p.turned(Turn::scale(k).then(Turn::at(x, y))), color);
    stroke(c, &[&[(13.5, 1.0), (13.5, 4.5), (10.0, 4.5)]], 2.0, k, x, y, color);
}

/// The light under the pointer, or the frame around what the keyboard is on.
pub fn mark(e: &Element, focus: bool, scale: f32) -> (Bitmap, f32, f32) {
    let room = 4.0;
    let mut c = Canvas::new(e.w + 2.0 * room, e.h + 2.0 * room, scale, -room, -room);
    let mut p = Path::new();
    p.round_rect(0.0, 0.0, e.w, e.h, e.round);
    if focus {
        let mut inner = Path::new();
        inner.round_rect(2.0, 2.0, e.w - 4.0, e.h - 4.0, (e.round - 2.0).max(2.0));
        c.fill(&p, LINK);
        c.cut(&inner);
    } else {
        c.fill(&p, WHITE.alpha(0.1));
    }
    (c.finish(), e.x - room, e.y - room)
}

/// The panel's shape in black, for the pictures and for a platform that shows it whole.
pub fn shape(edge: model::Edge) -> Path {
    if edge.side() {
        draw::notch_path(H, W, 6.0, 24.0, edge)
    } else {
        draw::notch_path(W, H, 6.0, 24.0, edge)
    }
}

/// Room around the panel for its shadow.
pub const SHADOW: f32 = 64.0;

/// The shadow alone, without what the panel itself covers. It's all blur, so for the black panel
/// it can be drawn small and shown large.
pub fn shadow(edge: model::Edge, glass: bool, scale: f32) -> Bitmap {
    let mut c = Canvas::new(W + 2.0 * SHADOW, H + 2.0 * SHADOW, scale, -SHADOW, -SHADOW);
    let p = if glass { frame(ROUND) } else { shape(edge) };
    // CSS: drop-shadow(0 12px 26px rgba(0,0,0,.45)), and for the glass box-shadow 0 24px 60px .5.
    let (down, blur, a) = if glass { (24.0, 30.0, 0.5) } else { (12.0, 26.0, 0.45) };
    c.blurred(blur, 1.0, |c| c.fill(&p.turned(Turn::at(0.0, down)), Color::hex(0).alpha(a)));
    if glass {
        c.cut(&p);
    }
    c.finish()
}

fn frame(r: f32) -> Path {
    let mut p = Path::new();
    p.round_rect(0.0, 0.0, W, H, r);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{example, Still, STATES};

    const NOW: i64 = 1_798_555_020_000;
    const ALL: &dyn Fn(&Session) -> bool = &|_| true;

    fn names(p: &Panel) -> Vec<String> {
        p.elements.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn says_the_same_as_the_design() {
        let p = panel(&example(State::Thinking, NOW), true, ALL, &Still(NOW), 1.0, Body::Black);
        let n = names(&p);
        assert_eq!(n[0], "Main account, Thinking. 81% session resets 3:50 PM, 84% week resets Mon 10:37 AM. Resets in 1 h 13 min. Will last at this pace");
        assert!(n.contains(&"Show api-server".to_string()) && n.contains(&"api-server: Planning the fix".to_string()), "{n:?}");
        assert!(n.contains(&"website: Finished 4 min ago".to_string()));
        assert!(n.contains(&"Accounts. Next: Studio".to_string()));
        assert!(n.contains(&"Work is out until 7:00 PM".to_string()) && n.contains(&"Sign in to Side projects".to_string()));
        assert!(n.contains(&"Check every account now. Checked 2 min ago".to_string()));
        let switch = p.elements.iter().find(|e| e.role == Role::Switch).unwrap();
        assert!(switch.on && switch.action == Some(Action::Automatic(false)));
        assert_eq!(p.icons.len(), 3);
    }

    #[test]
    fn everything_stays_inside_the_panel_in_every_state() {
        for state in STATES {
            for scale in [1.0, 1.5] {
                let p = panel(&example(state, NOW), true, ALL, &Still(NOW), scale, Body::Black);
                assert_eq!((p.bitmap.w, p.bitmap.h), ((W * scale) as usize, (H * scale) as usize));
                for e in &p.elements {
                    assert!(e.x >= 10.0 && e.y >= 0.0 && e.x + e.w <= W - 6.0 && e.y + e.h <= H - 4.0, "{e:?}");
                }
            }
        }
    }

    #[test]
    fn long_names_never_run_into_what_is_next_to_them() {
        let mut s = example(State::Needs, NOW);
        let long = "Client with a really rather long name that goes on";
        s.lines[0].name = long.into();
        s.lines[2].name = long.into();
        s.sessions[0].name = long.into();
        s.sessions[0].detail = Some("Something quite long that it asks about".into());
        let p = panel(&s, true, ALL, &Still(NOW), 1.0, Body::Black);
        // The gap between the name and the state's word has nothing in it.
        let word = text::width("Needs you", bold(640.0));
        let gap = (RIGHT - word - 6.0) as usize;
        assert!((30..50).all(|y| p.bitmap.px[y * p.bitmap.w + gap] >> 24 < 60));
        assert!(names(&p)[0].starts_with(long), "a screen reader still says all of it");
    }

    #[test]
    fn more_than_two_sessions_and_more_than_five_lines() {
        let mut s = example(State::Working, NOW);
        for i in 0..3 {
            s.sessions.push(Session { id: format!("s{i}"), name: format!("more {i}"), ..s.sessions[1].clone() });
            s.lines.push(Line { id: format!("l{i}"), name: format!("Line {i}"), ..Line::default() });
        }
        s.line = Some("l2".into());
        s.next = Some("l1".into());
        let p = panel(&s, true, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p).contains(&"4 more in the app".to_string()));
        assert_eq!(shown_lines(&s).iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["l2", "l1", "account:main", "account:work", "account:studio"]);
    }

    #[test]
    fn nothing_there_yet_or_nobody_answering() {
        let empty = Snapshot { automatic: true, ..Snapshot::default() };
        let p = panel(&empty, true, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p)[0].starts_with("No accounts yet."));
        assert_eq!(p.elements.last().unwrap().action, Some(Action::OpenApp));
        let p = panel(&empty, false, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p)[0].contains("isn't answering"));
        assert_eq!(p.elements.last().unwrap().action, Some(Action::Start));
        let mut quiet = example(State::Idle, NOW);
        quiet.sessions.clear();
        assert!(names(&panel(&quiet, true, ALL, &Still(NOW), 1.0, Body::Black)).contains(&"No sessions right now".to_string()));
    }

    #[test]
    fn the_time_under_a_ring_always_fits() {
        let c = Still(NOW);
        let h = 3_600_000;
        assert_eq!(brief(&c, NOW + 73 * 60_000), "3:50 PM");
        assert_eq!(brief(&c, NOW + 10 * h), "12:37 AM", "tomorrow, but within a day");
        assert_eq!(brief(&c, NOW + 49 * h), "Thu 3 PM");
        assert_eq!(brief(&c, NOW + 30 * 24 * h), "Jan 28");
        for i in 0..24 * 7 {
            let w = text::width(&brief(&c, NOW + i * h), style(12.0, 400.0, 86.0));
            assert!(w <= 65.0, "{} is {w} wide", brief(&c, NOW + i * h));
        }
    }

    #[test]
    fn a_session_without_a_window_has_no_show_button() {
        let p = panel(&example(State::Idle, NOW), true, &|s| s.name == "website", &Still(NOW), 1.0, Body::Black);
        assert!(!names(&p).contains(&"Show api-server".to_string()) && names(&p).contains(&"Show website".to_string()));
    }

    #[test]
    fn offline_says_it_waits_and_a_key_says_how_it_is_paid() {
        let p = panel(&example(State::Offline, NOW), true, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p)[0].contains("Offline") && names(&p)[0].contains("No internet. Waiting to reconnect"), "{}", names(&p)[0]);
        let mut s = example(State::Working, NOW);
        s.line = Some("key:backup".into());
        let p = panel(&s, true, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p)[0].contains("Credit pay as you go") && names(&p)[0].contains("Never resets") && names(&p)[0].contains("Work is back at 7:00 PM"), "{}", names(&p)[0]);
    }

    #[test]
    fn a_signed_out_line_in_use_says_so() {
        let mut s = example(State::Needs, NOW);
        s.line = Some("account:side".into());
        let p = panel(&s, true, ALL, &Still(NOW), 1.0, Body::Black);
        assert!(names(&p)[0].starts_with("Side projects, Needs you. Signed out, Sign in again in the app. Another account takes over"), "{}", names(&p)[0]);
    }

    #[test]
    fn says_when_it_runs_out_too_early() {
        let h = 3_600_000;
        let l = Line { session: Some(50.0), session_resets: Some(NOW + 4 * h), ..Line::default() };
        assert_eq!(outlook(&Line { session: Some(90.0), session_resets: Some(NOW + 5 * h - 600_000), ..l.clone() }, &Still(NOW)), ("Resets in 4 h 50 min".into(), String::new()), "ten minutes in");
        // Half is gone after one hour of five: the rest lasts one more.
        assert_eq!(outlook(&l, &Still(NOW)), ("Resets in 4 h".into(), "Lasts until about 3:37 PM".into()));
        assert_eq!(outlook(&Line { session: Some(100.0), ..l.clone() }, &Still(NOW)).1, "Nothing used yet");
        assert_eq!(outlook(&Line { session: Some(60.0), session_resets: Some(NOW + h), ..l }, &Still(NOW)).1, "Will last at this pace");
    }
}
