//! What the gateway says is going on: its snapshot (native/spec/live-state.md), as the notch
//! needs it, with the colours and words for each state.

use crate::json::Json;
use crate::raster::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum State {
    Needs,
    /// No connection. Grey and still, never red: it passes by itself.
    Offline,
    Limit,
    Working,
    Thinking,
    #[default]
    Idle,
}

pub const STATES: [State; 6] = [State::Thinking, State::Working, State::Needs, State::Limit, State::Idle, State::Offline];

impl State {
    pub fn named(name: &str) -> State {
        match name {
            "needs" => State::Needs,
            "offline" => State::Offline,
            "limit" => State::Limit,
            "working" => State::Working,
            "thinking" => State::Thinking,
            _ => State::Idle,
        }
    }
    pub fn name(self) -> &'static str {
        ["needs", "offline", "limit", "working", "thinking", "idle"][self as usize]
    }
    /// What the panel says next to the line's name.
    pub fn word(self) -> &'static str {
        match self {
            State::Needs => "Needs you",
            State::Offline => "Offline",
            State::Limit => "At limit",
            State::Working => "Working",
            State::Thinking => "Thinking",
            State::Idle => "Idle",
        }
    }
    /// The blurred icon under the sharp one, and the light around it.
    pub fn glow(self) -> Color {
        Color::hex(match self {
            State::Thinking => 0xFF7A1A,
            State::Working => 0x22D873,
            State::Needs => 0xFFFFFF,
            State::Limit => 0xFF3B2E,
            State::Idle => 0x3E93FF,
            State::Offline => 0x8A837C,
        })
    }
    pub fn icon(self) -> Color {
        Color::hex(match self {
            State::Thinking => 0xFF9440,
            State::Working => 0x4BEB93,
            State::Needs => 0xFFFFFF,
            State::Limit => 0xFF5A4E,
            State::Idle => 0x6BADFF,
            State::Offline => 0xB9B2AB,
        })
    }
    /// The rings: the session, and the week.
    pub fn rings(self) -> (Color, Color) {
        let (a, b) = match self {
            State::Thinking => (0xFF7A1A, 0xFFC394),
            State::Working => (0x2BDD7B, 0xB4F7D2),
            State::Needs => (0xFFFFFF, 0xB9B2AB),
            State::Limit => (0xFF4639, 0xFFB0A9),
            State::Idle => (0x4C9BFF, 0xBBD9FF),
            State::Offline => (0x8A837C, 0x6B655F),
        };
        (Color::hex(a), Color::hex(b))
    }
    /// The light around the closed notch.
    pub fn halo(self) -> Color {
        match self {
            State::Thinking => Color::hex(0xFF7014).alpha(0.6),
            State::Working => Color::hex(0x28E16E).alpha(0.5),
            State::Needs => Color::hex(0xFFFFFF).alpha(0.6),
            State::Limit => Color::hex(0xFF3222).alpha(0.6),
            State::Idle => Color::hex(0x3684FF).alpha(0.5),
            State::Offline => Color::hex(0x8A837C).alpha(0.35),
        }
    }
    /// The thin line: its colour, and the brighter middle.
    pub fn bar(self) -> (Color, Color) {
        let (a, b) = match self {
            State::Thinking => (0xFF7A1A, 0xFFB074),
            State::Working => (0x35D07F, 0xA9FFD0),
            State::Needs => (0xFFFFFF, 0xFFFFFF),
            State::Limit => (0xFF4B3E, 0xFF8A7E),
            State::Idle => (0x5AA9FF, 0xA9D2FF),
            State::Offline => (0x8A837C, 0xB9B2AB),
        };
        (Color::hex(a), Color::hex(b))
    }
    /// The state's word and first dot in the panel.
    pub fn ink(self) -> Color {
        self.bar().0
    }
    /// The states that announce themselves.
    pub fn loud(self) -> bool {
        matches!(self, State::Needs | State::Limit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    /// The line in use.
    Active,
    #[default]
    Ready,
    /// Out of usage, or a key that can't be used.
    Out,
    /// Has to sign in again.
    SignIn,
    /// Switched off.
    Off,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub id: String,
    pub name: String,
    pub status: Status,
    pub key: bool,
    pub session: Option<f32>,
    pub week: Option<f32>,
    /// Times are in milliseconds, as the gateway sends them.
    pub session_resets: Option<i64>,
    pub week_resets: Option<i64>,
    pub back: Option<i64>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub state: State,
    pub detail: Option<String>,
    pub at: i64,
    pub pid: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    Top,
    Left,
    Right,
    Bottom,
}

impl Edge {
    pub fn side(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
    pub fn name(self) -> &'static str {
        ["top", "left", "right", "bottom"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Over {
    #[default]
    Shrink,
    Stay,
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Duo,
    All,
    One,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotchSettings {
    pub on: bool,
    pub edge: Edge,
    pub at: f32,
    pub thin: bool,
    pub numbers: bool,
    pub over: Over,
    pub click_to_open: bool,
    pub hidden_until: Option<i64>,
}

impl Default for NotchSettings {
    fn default() -> Self {
        NotchSettings { on: true, edge: Edge::Top, at: 0.5, thin: false, numbers: false, over: Over::Shrink, click_to_open: false, hidden_until: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSettings {
    pub on: bool,
    pub look: Look,
    pub numbers: bool,
    pub pop_up: bool,
    pub click_opens_app: bool,
    pub left: bool,
    pub tray: bool,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        WidgetSettings { on: false, look: Look::Duo, numbers: false, pop_up: true, click_opens_app: false, left: false, tray: false }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Snapshot {
    pub state: State,
    pub line: Option<String>,
    pub automatic: bool,
    pub next: Option<String>,
    pub checked: Option<i64>,
    pub checking: bool,
    /// What to say about the connection, when it's lost.
    pub connection: Option<String>,
    pub sessions: Vec<Session>,
    pub lines: Vec<Line>,
    pub notch: NotchSettings,
    pub widget: WidgetSettings,
}

impl Snapshot {
    pub fn parse(text: &str) -> Option<Snapshot> {
        let j = Json::parse(text)?;
        if j.get("v").number() != Some(1.0) {
            return None;
        }
        let ms = |v: &Json| v.number().filter(|n| *n > 0.0).map(|n| n as i64);
        let some = |v: &Json| v.text().filter(|t| !t.is_empty()).map(str::to_string);
        let left = |v: &Json| v.number().map(|n| (n as f32).clamp(0.0, 100.0));
        let lines = j.get("lines").list().iter().map(|l| Line {
            id: l.get("id").string(),
            name: l.get("name").string(),
            status: match l.get("status").text().unwrap_or("") {
                "active" => Status::Active,
                "out" => Status::Out,
                "signin" => Status::SignIn,
                "off" => Status::Off,
                _ => Status::Ready,
            },
            key: l.get("key").is(),
            session: left(l.get("sessionLeft")),
            week: left(l.get("weekLeft")),
            session_resets: ms(l.get("sessionResetsAt")),
            week_resets: ms(l.get("weekResetsAt")),
            back: ms(l.get("backAt")),
            problem: some(l.get("problem")),
        });
        let sessions = j.get("sessions").list().iter().map(|s| Session {
            id: s.get("id").string(),
            name: s.get("name").string(),
            state: State::named(s.get("state").text().unwrap_or("")),
            detail: some(s.get("detail")),
            at: ms(s.get("at")).unwrap_or(0),
            pid: s.get("pid").number().map(|n| n as u32).filter(|p| *p > 0),
        });
        let n = j.get("settings").get("notch");
        let w = j.get("settings").get("widget");
        let connection = j.get("connection");
        Some(Snapshot {
            state: State::named(j.get("state").text().unwrap_or("")),
            line: some(j.get("line")),
            automatic: j.get("automatic").is(),
            next: some(j.get("next")),
            checked: ms(j.get("checkedAt")),
            checking: j.get("checking").is(),
            connection: if connection.get("ok") == &Json::Bool(false) { Some(some(connection.get("text")).unwrap_or_else(|| "No internet. Waiting to reconnect.".into())) } else { None },
            sessions: sessions.collect(),
            lines: lines.collect(),
            notch: NotchSettings {
                on: n.get("on") != &Json::Bool(false),
                edge: match n.get("edge").text() {
                    Some("left") => Edge::Left,
                    Some("right") => Edge::Right,
                    Some("bottom") => Edge::Bottom,
                    _ => Edge::Top,
                },
                at: n.get("at").number().unwrap_or(0.5).clamp(0.0, 1.0) as f32,
                thin: n.get("size").text() == Some("thin"),
                numbers: n.get("numbers").is(),
                over: match n.get("over").text() {
                    Some("stay") => Over::Stay,
                    Some("hide") => Over::Hide,
                    _ => Over::Shrink,
                },
                click_to_open: n.get("open").text() == Some("click"),
                hidden_until: ms(n.get("hiddenUntil")),
            },
            widget: WidgetSettings {
                on: w.get("on").is(),
                look: match w.get("look").text() {
                    Some("all") => Look::All,
                    Some("one") => Look::One,
                    _ => Look::Duo,
                },
                numbers: w.get("numbers").is(),
                pop_up: w.get("popUp") != &Json::Bool(false),
                click_opens_app: w.get("click").text() == Some("app"),
                left: w.get("side").text() == Some("left"),
                tray: w.get("tray").is(),
            },
        })
    }
    /// The line in use.
    pub fn current(&self) -> Option<&Line> {
        self.line.as_ref().and_then(|id| self.lines.iter().find(|l| l.id == *id))
    }
    pub fn upcoming(&self) -> Option<&Line> {
        self.next.as_ref().and_then(|id| self.lines.iter().find(|l| l.id == *id))
    }
    /// What's left of the line in use, for the rings: (session, week). A key has no limits, so
    /// its rings are full; at a limit they're empty.
    pub fn left(&self) -> (f32, f32) {
        if self.state == State::Limit {
            return (0.0, 0.0);
        }
        self.current().map_or((100.0, 100.0), Line::left)
    }
    /// The number next to the rings: what's left, or when usage is back.
    pub fn number(&self, clock: &dyn Clock) -> String {
        if self.state == State::Limit {
            let back = self.lines.iter().filter_map(|l| l.back).min();
            return back.map_or_else(|| "–".into(), |t| short_time(clock.local(t)));
        }
        match self.current() {
            Some(l) if l.key => "∞".into(),
            Some(l) => l.session.map_or_else(|| "–".into(), |v| format!("{}%", v.round())),
            None => "–".into(),
        }
    }
    /// The next moment a number on the closed notch changes by itself (ms).
    pub fn next_change(&self, now: i64) -> Option<i64> {
        self.lines.iter().flat_map(|l| [l.session_resets, l.week_resets, l.back]).flatten().filter(|t| *t > now).min()
    }
}

impl Line {
    pub fn left(&self) -> (f32, f32) {
        if self.key {
            return (100.0, 100.0);
        }
        (self.session.unwrap_or(100.0), self.week.or(self.session).unwrap_or(100.0))
    }
    /// The name in the panel's small row: its first word, "Key" for a key.
    pub fn short(&self) -> String {
        if self.key && self.name.to_lowercase().split_whitespace().any(|w| w == "key") {
            return "Key".into();
        }
        self.name.split_whitespace().next().unwrap_or("").to_string()
    }
}

/// A moment on the person's own clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

/// Each platform knows the time zone.
pub trait Clock {
    fn now(&self) -> i64;
    fn local(&self, ms: i64) -> Local;
}

/// "3:50"
pub fn short_time(t: Local) -> String {
    format!("{}:{:02}", if t.hour % 12 == 0 { 12 } else { t.hour % 12 }, t.minute)
}
/// "3:50 PM"
pub fn time(t: Local) -> String {
    format!("{} {}", short_time(t), if t.hour < 12 { "AM" } else { "PM" })
}
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// "3:50 PM" today, "Mon 10:37 AM" in the next days, "Jan 8" later.
pub fn when(clock: &dyn Clock, ms: i64) -> String {
    let (now, then) = (clock.local(clock.now()), clock.local(ms));
    if (now.year, now.month, now.day) == (then.year, then.month, then.day) {
        return time(then);
    }
    if ms - clock.now() < 6 * 86_400_000 + 43_200_000 {
        return format!("{} {}", DAYS[then.weekday as usize % 7], time(then));
    }
    format!("{} {}", MONTHS[(then.month as usize + 11) % 12], then.day)
}
/// "1 h 13 min", "5 d 20 h", "4 min"
pub fn lasting(ms: i64) -> String {
    let min = (ms.max(0) + 59_999) / 60_000;
    let (big, small, a, b) = if min < 60 {
        return format!("{min} min");
    } else if min < 24 * 60 {
        (min / 60, min % 60, "h", "min")
    } else {
        (min / 1440, min % 1440 / 60, "d", "h")
    };
    if small == 0 { format!("{big} {a}") } else { format!("{big} {a} {small} {b}") }
}
/// "just now", "4 min ago", "2 h ago"
pub fn ago(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => "just now".into(),
        1..=59 => format!("{min} min ago"),
        60..=2879 => format!("{} h ago", min / 60),
        _ => format!("{} d ago", min / 1440),
    }
}

/// A clock for tests and pictures: it stands still, in UTC.
pub struct Still(pub i64);
impl Clock for Still {
    fn now(&self) -> i64 {
        self.0
    }
    fn local(&self, ms: i64) -> Local {
        let secs = ms.div_euclid(1000);
        let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
        // Civil date from days since 1970 (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Local {
            year: (yoe + era * 400 + i64::from(month <= 2)) as i32,
            month: month as u32,
            day: (doy - (153 * mp + 2) / 5 + 1) as u32,
            weekday: (days + 4).rem_euclid(7) as u32,
            hour: (rest / 3600) as u32,
            minute: (rest % 3600 / 60) as u32,
        }
    }
}

/// The design's own example (its names, numbers and times), for pictures and `--demo`.
pub fn example(state: State, now: i64) -> Snapshot {
    const M: i64 = 60_000;
    const H: i64 = 60 * M;
    let line = |id: &str, name: &str| Line { id: id.into(), name: name.into(), ..Line::default() };
    let limit = state == State::Limit;
    let (main_back, work_back, studio_back) = (now + 73 * M, now + 4 * H + 23 * M, now + 103 * M);
    let out = |l: Line, back: i64| Line { status: Status::Out, session: Some(0.0), back: Some(back), ..l };
    let mut main = Line { status: Status::Active, session: Some(81.0), week: Some(84.0), session_resets: Some(main_back), week_resets: Some(now + 5 * 24 * H + 20 * H), ..line("account:main", "Main account") };
    let mut studio = Line { session: Some(100.0), week: Some(100.0), session_resets: Some(studio_back), week_resets: Some(now + 6 * 24 * H + 20 * H), ..line("account:studio", "Studio") };
    let mut key = Line { key: true, ..line("key:backup", "Backup key") };
    if limit {
        main = out(main, main_back);
        studio = out(studio, studio_back);
        key.status = Status::Out;
        key.problem = Some("Backup key has no credit left.".into());
    }
    let detail = match state {
        State::Thinking => "Planning the fix",
        State::Working => "Editing src/router.js",
        State::Needs => "Run npm test?",
        State::Limit => "Continues at 3:50 PM",
        State::Idle => "Finished just now",
        State::Offline => "Waiting to reconnect",
    };
    Snapshot {
        state,
        line: Some(main.id.clone()),
        automatic: true,
        next: (!limit).then(|| studio.id.clone()),
        checked: Some(now - 2 * M),
        connection: (state == State::Offline).then(|| "No internet. Waiting to reconnect.".to_string()),
        sessions: vec![
            Session { id: "a".into(), name: "api-server".into(), state, detail: Some(detail.into()), at: now - 5000, pid: Some(1) },
            Session { id: "b".into(), name: "website".into(), state: State::Idle, detail: None, at: now - 4 * M, pid: Some(2) },
        ],
        lines: vec![main, out(line("account:work", "Work"), work_back), studio, Line { status: Status::SignIn, ..line("account:side", "Side projects") }, key],
        ..Snapshot::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_snapshot() {
        let s = Snapshot::parse(r#"{"v":1,"state":"working","line":"account:default","automatic":true,"next":"account:studio","checkedAt":1798541834000,"checking":false,"connection":{"ok":true},
            "sessions":[{"id":"a1","name":"api-server","state":"working","detail":"Editing router.js","at":1798541830000,"pid":4120}],
            "lines":[{"id":"account:default","name":"Main account","status":"active","sessionLeft":81,"weekLeft":84,"sessionResetsAt":1798546200000,"weekResetsAt":1799059020000,"backAt":null,"problem":null,"key":false},
                     {"id":"key:x","name":"Backup key","status":"out","sessionLeft":null,"weekLeft":null,"problem":"No credit","key":true}],
            "settings":{"notch":{"on":true,"edge":"left","at":0.25,"size":"thin","numbers":true,"over":"hide","open":"click","hiddenUntil":null},"widget":{"on":true,"look":"all","popUp":false,"click":"app","side":"left"}}}"#).unwrap();
        assert_eq!(s.state, State::Working);
        assert_eq!(s.left(), (81.0, 84.0));
        assert_eq!(s.current().unwrap().short(), "Main");
        assert_eq!(s.lines[1].short(), "Key");
        assert_eq!((s.notch.edge, s.notch.thin, s.notch.over, s.notch.click_to_open), (Edge::Left, true, Over::Hide, true));
        assert_eq!((s.widget.on, s.widget.look, s.widget.pop_up, s.widget.left), (true, Look::All, false, true));
        assert_eq!(s.connection, None);
        assert_eq!(Snapshot::parse("{\"v\":2}"), None);
        assert_eq!(Snapshot::parse("junk"), None);
    }

    #[test]
    fn says_times_the_way_people_do() {
        // Tuesday, December 29, 2026, 14:37 UTC.
        let c = Still(1_798_555_020_000);
        assert_eq!(c.local(c.0), Local { year: 2026, month: 12, day: 29, weekday: 2, hour: 14, minute: 37 });
        assert_eq!(when(&c, c.0 + 73 * 60_000), "3:50 PM");
        assert_eq!(when(&c, c.0 + 86_400_000 * 3), "Fri 2:37 PM");
        assert_eq!(when(&c, c.0 + 86_400_000 * 10), "Jan 8");
        assert_eq!(lasting(73 * 60_000), "1 h 13 min");
        assert_eq!(lasting(120 * 60_000), "2 h");
        assert_eq!(lasting((5 * 24 + 20) * 3_600_000), "5 d 20 h");
        assert_eq!(ago(4 * 60_000), "4 min ago");
        assert_eq!(ago(100), "just now");
    }

    #[test]
    fn the_number_at_a_limit_is_when_usage_is_back() {
        let c = Still(1_798_555_020_000);
        assert_eq!(example(State::Limit, c.0).number(&c), "3:50");
        assert_eq!(example(State::Working, c.0).number(&c), "81%");
        assert_eq!(example(State::Working, c.0).next_change(c.0), Some(c.0 + 73 * 60_000));
    }
}
