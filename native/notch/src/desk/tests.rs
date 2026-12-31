use super::*;
use notch_core::model::Still;
use std::cell::RefCell;

thread_local!(static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });

/// Writes down what it's told to do.
#[derive(Default)]
struct Paper {
    timers: HashMap<Timer, u32>,
    look: Option<Look>,
    panel: Option<Area>,
    touch: Option<Area>,
    under: (bool, bool),
    front: Option<u32>,
    raised: Option<u32>,
    keys: bool,
    widget: Option<Wish>,
    marked: bool,
    menu: Vec<(String, bool)>,
    camera: Option<Area>,
}
impl Desk for Paper {
    type Window = u32;
    fn screen(&self) -> Screen {
        Screen { all: Area::new(0.0, 0.0, 1920.0, 1080.0), free: Area::new(0.0, 0.0, 1920.0, 1040.0), scale: 1.0, camera: self.camera }
    }
    fn timer(&mut self, t: Timer, ms: u32) {
        self.timers.insert(t, ms);
    }
    fn no_timer(&mut self, t: Timer) {
        self.timers.remove(&t);
    }
    fn closed(&mut self, look: &Look, _: bool) {
        self.look = Some(look.clone());
    }
    fn open(&mut self, o: Opening) {
        self.panel = Some(o.open);
    }
    fn page(&mut self, _: &Panel, _: bool) {}
    fn mark(&mut self, m: Option<(Bitmap, f32, f32)>) {
        self.marked = m.is_some();
    }
    fn shut(&mut self, _: Option<Area>, _: bool) -> u32 {
        self.panel = None;
        360
    }
    fn gone(&mut self) {}
    fn touch(&mut self, at: Option<Area>, _: bool) {
        self.touch = at;
    }
    fn follow(&mut self, _: Area) {}
    fn widget(&mut self, w: Option<&Wish>) {
        self.widget = w.cloned();
    }
    fn widget_at(&self) -> Option<Area> {
        Some(Area::new(1700.0, 1044.0, 24.0, 32.0))
    }
    fn under(&mut self, _: Area) -> (bool, bool) {
        self.under
    }
    fn front(&self) -> Option<u32> {
        self.front
    }
    fn find(&self, pid: u32) -> Option<u32> {
        Some(pid)
    }
    fn raise(&mut self, w: u32) {
        self.raised = Some(w);
    }
    fn keyboard(&mut self, take: bool) {
        self.keys = take;
    }
    fn menu(&mut self, _: f32, _: f32, items: Vec<(String, bool)>) {
        self.menu = items;
    }
}

const NOW: i64 = 1_798_000_000_000;
fn app(desk: Paper) -> App<Paper, Still> {
    let mut a = App::new(desk, Still(NOW), Options::default(), false);
    a.ask = |m, p, b| ASKED.with_borrow_mut(|v| v.push(format!("{m} {p} {b}")));
    a.open_app = || ASKED.with_borrow_mut(|v| v.push("app".into()));
    ASKED.with_borrow_mut(Vec::clear);
    a.start();
    a
}
fn asked() -> Vec<String> {
    ASKED.with_borrow_mut(std::mem::take)
}
fn news(state: &str, more: &str) -> Event {
    Event::News(Some(format!(
        r#"{{"v":1,"state":"{state}","line":"account:main","automatic":true,"next":"key:b","checkedAt":{NOW},"checking":false,"connection":{{"ok":true}},"sessions":[{{"id":"a","name":"api","state":"{state}","detail":"Editing","at":1,"pid":7}}],"lines":[{{"id":"account:main","name":"Main","status":"active","sessionLeft":80,"weekLeft":60,"key":false}},{{"id":"key:b","name":"Backup","status":"ready","sessionLeft":null,"weekLeft":null,"key":true}}],"settings":{{"notch":{{"on":true,"edge":"top","at":0.5,"size":"icons","numbers":false,"over":"shrink","open":"hover","hiddenUntil":null}},"widget":{{"on":false{more}}}}}}}"#
    )))
}
fn shown(a: &App<Paper, Still>) -> Shown {
    a.desk.look.as_ref().unwrap().shown
}

#[test]
fn opens_after_a_rest_and_closes_after_leaving() {
    let mut a = app(Paper::default());
    assert!(a.handle(news("working", "")));
    assert_eq!(shown(&a), Shown::Icons);
    assert_eq!(a.desk.touch, Some(Area::new(924.0, 0.0, 72.0, 28.0)));
    a.handle(Event::Move(950.0, 10.0));
    assert_eq!(a.desk.timers[&Timer::Rest], 320);
    a.handle(Event::Timer(Timer::Rest));
    assert_eq!(a.desk.panel, Some(Area::new(774.0, 0.0, 372.0, 440.0)));
    assert!(a.desk.timers.contains_key(&Timer::Clock));
    a.handle(Event::Left);
    assert_eq!(a.desk.timers[&Timer::Leave], 260);
    a.handle(Event::Timer(Timer::Leave));
    assert!(a.desk.panel.is_none() && !a.desk.timers.contains_key(&Timer::Clock), "no clock runs while it's closed");
    assert_eq!(shown(&a), Shown::Icons);
}

#[test]
fn stays_out_of_the_way_and_drops_down_when_claude_needs_you() {
    let mut a = app(Paper { under: (true, false), ..Default::default() });
    a.handle(news("working", ""));
    assert_eq!(shown(&a), Shown::Thin);
    assert_eq!(a.desk.touch, None, "clicks go to the app beneath");
    a.handle(news("needs", ""));
    assert_eq!(shown(&a), Shown::Icons);
    assert_eq!(a.desk.timers[&Timer::Drop], 5000);
    a.handle(Event::Timer(Timer::Drop));
    assert_eq!(shown(&a), Shown::Thin);
    a.desk.under = (true, true);
    a.handle(Event::Under);
    assert_eq!(shown(&a), Shown::Nothing, "never over full screen");
    a.handle(Event::Shortcut);
    assert!(a.desk.panel.is_none());
    a.desk.under = (false, false);
    a.handle(Event::Locked(true));
    assert_eq!(shown(&a), Shown::Nothing);
    a.handle(Event::Locked(false));
    assert_eq!(shown(&a), Shown::Icons);
}

#[test]
fn what_is_clicked_happens() {
    let mut a = app(Paper::default());
    a.handle(news("working", ""));
    a.handle(Event::Press(950.0, 10.0));
    a.handle(Event::Release(951.0, 10.0));
    assert!(a.desk.panel.is_some(), "a click opens it, too");
    let find = |a: &App<Paper, Still>, f: &dyn Fn(&Action) -> bool| {
        let (e, at, _) = a.elements();
        let e = e.iter().find(|e| e.action.as_ref().is_some_and(f)).unwrap();
        (at.x + e.x + e.w / 2.0, at.y + e.y + e.h / 2.0)
    };
    let (x, y) = find(&a, &|x| *x == Action::Use("key:b".into()));
    a.handle(Event::Move(x, y));
    assert!(a.desk.marked);
    a.handle(Event::Press(x, y));
    a.handle(Event::Release(x, y));
    assert_eq!(asked(), [r#"PUT /api/pin {"type":"key","id":"b"}"#]);
    let (x, y) = find(&a, &|x| matches!(x, Action::Show(_)));
    a.handle(Event::Press(x, y));
    a.handle(Event::Release(x, y));
    assert_eq!(a.desk.raised, Some(7));
    assert!(a.desk.panel.is_none());
}

#[test]
fn the_keyboard_works_and_gives_itself_back() {
    let mut a = app(Paper::default());
    a.handle(news("idle", ""));
    a.handle(Event::Shortcut);
    assert!(a.desk.panel.is_some() && a.desk.keys && a.desk.marked);
    a.handle(Event::Left);
    assert!(!a.desk.timers.contains_key(&Timer::Leave), "the pointer doesn't close what the keyboard opened");
    // Backwards from the first: "Check", then "Open app".
    a.handle(Event::Key(Key::Back));
    a.handle(Event::Key(Key::Back));
    a.handle(Event::Key(Key::Use));
    assert_eq!(asked(), ["app"]);
    assert!(!a.desk.keys && a.desk.panel.is_none());
}

#[test]
fn is_dragged_to_another_edge() {
    let mut a = app(Paper::default());
    a.handle(news("idle", ""));
    a.handle(Event::Press(950.0, 10.0));
    a.handle(Event::Move(952.0, 12.0));
    a.handle(Event::Move(1900.0, 520.0));
    a.handle(Event::Release(1900.0, 520.0));
    assert_eq!(asked(), [r#"PATCH /api/settings {"notch":{"edge":"right","at":0.5000}}"#]);
    assert_eq!(a.desk.look.as_ref().unwrap().edge, Edge::Right);
    assert_eq!(a.desk.touch, Some(Area::new(1892.0, 484.0, 28.0, 72.0)));
}

#[test]
fn the_widget_opens_its_own_panel_and_announces_only_without_the_notch() {
    let mut a = app(Paper::default());
    let only = |state: &str| match news(state, r#","on":true,"popUp":true"#) {
        Event::News(Some(t)) => Event::News(Some(t.replace(r#""notch":{"on":true"#, r#""notch":{"on":false"#))),
        e => e,
    };
    a.handle(only("working"));
    assert!(a.desk.widget.is_some() && shown(&a) == Shown::Nothing);
    a.handle(only("needs"));
    assert_eq!(a.desk.panel, Some(Area::new(1526.0, 590.0, 372.0, 440.0)), "above the bar it's in");
    a.handle(Event::Timer(Timer::Alone));
    assert!(a.desk.panel.is_none());
    a.handle(Event::Widget { keyboard: false });
    assert!(a.desk.panel.is_some());
    a.handle(Event::Widget { keyboard: false });
    assert!(a.desk.panel.is_none());
    a.handle(Event::WidgetMenu(1.0, 1.0));
    let last = a.desk.menu.len() - 1;
    assert_eq!(a.desk.menu[last].0, "Turn the widget off");
    a.handle(Event::Picked(Some(last)));
    assert_eq!(asked(), [r#"PATCH /api/settings {"widget":{"on":false}}"#]);
    // Both off: it's time to go.
    let off = match only("idle") {
        Event::News(Some(t)) => Event::News(Some(t.replace(r#""widget":{"on":false,"on":true"#, r#""widget":{"on":false"#))),
        e => e,
    };
    assert!(!a.handle(off));
}

#[test]
fn keeps_clear_of_a_camera_and_moves_with_the_menu() {
    let camera = Some(Area::new(860.0, 0.0, 200.0, 32.0));
    let mut a = app(Paper { camera, ..Default::default() });
    a.handle(news("idle", ""));
    let at = a.desk.touch.unwrap();
    assert_eq!(at.x, 1068.0);
    a.handle(Event::Menu(1100.0, 10.0));
    assert_eq!(a.desk.menu[0].0, "Open app");
    let i = a.desk.menu.iter().position(|(t, _)| t == "Left edge").unwrap();
    a.handle(Event::Picked(Some(i)));
    assert_eq!(asked(), [r#"PATCH /api/settings {"notch":{"edge":"left","at":0.5}}"#]);
    a.handle(Event::Picked(None));
    assert!(asked().is_empty());
}

#[test]
fn an_answered_prompt_is_told_to_the_gateway() {
    let mut a = app(Paper { front: Some(7), ..Default::default() });
    a.handle(news("needs", ""));
    assert_eq!(a.desk.timers[&Timer::Seen], 5000);
    a.handle(Event::Timer(Timer::Seen));
    assert_eq!(asked(), [r#"POST /api/answered {"session":"a"}"#]);
    a.handle(Event::News(None));
    assert_eq!(a.desk.look.as_ref().unwrap().state, State::Offline);
}
