//! The notch on macOS: windows that never take the focus, above everything but full screen apps,
//! and pictures that Core Animation moves by itself. This program sleeps in the run loop.
//!
//! It asks for no permission. Other apps' windows are looked at only for where they are (never
//! their names or contents), when another app comes to the front or the space changes; macOS tells
//! that without asking. A click on the thin line can't be passed on without a permission, so over
//! an app the line lets everything through, and the panel opens with the shortcut or from the menu
//! bar.

mod shapes;

use crate::desk::pictures::{strip, Strip};
use crate::desk::{App, Desk, Event, Key, Look, Opening, Screen, Timer, Wish};
use crate::options::Options;
use crate::unix::{self, WallClock};
use block2::RcBlock;
use notch_core::draw::{self, HALO};
use notch_core::model::Edge;
use notch_core::motion::{Spring, CLOSE, OPEN, STEPS_A_SECOND};
use notch_core::panel::{Element, Panel, Role, SHADOW};
use notch_core::place::{Area, Shown};
use notch_core::raster::Bitmap;
use notch_core::text;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGImage, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{ns_string, NSArray, NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNumber, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSTimer};
use objc2_quartz_core::*;
use shapes::{image, notch, object};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Duration;

thread_local! {
    static APP: RefCell<Option<App<Mac, WallClock>>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The buttons of the open panel a screen reader was told about.
    static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What happened, dealt with one after the other. Something that happens while another thing is
/// being dealt with waits for its turn.
fn note(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
    let Some(mut app) = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.take())) else { return };
    loop {
        let all = EVENTS.with_borrow_mut(std::mem::take);
        if all.is_empty() {
            break;
        }
        for e in all {
            if !app.handle(e) {
                unix::leave();
                std::process::exit(0);
            }
        }
    }
    tell_screen_readers(&app);
    APP.with_borrow_mut(|a| *a = Some(app));
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
}
/// From another thread to this one.
fn send(e: Event) {
    extern "C" fn take(p: *mut c_void) {
        note(*unsafe { Box::from_raw(p.cast::<Event>()) });
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(Box::new(e)).cast(), take) };
}

// ------------------------------------------------------------------ our own kinds of things

define_class!(
    /// A window that takes the keyboard only when it's told to.
    // SAFETY: NSPanel may be subclassed, and nothing here has a Drop.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClaudeNonstopPane"]
    #[ivars = Cell<bool>]
    struct Pane;

    impl Pane {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().get()
        }
        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            let _: () = unsafe { msg_send![super(self), resignKeyWindow] };
            note(Event::Unfocused);
        }
    }
);

impl Pane {
    fn new(mtm: MainThreadMarker) -> Retained<Pane> {
        let this = Pane::alloc(mtm).set_ivars(Cell::new(false));
        let nothing = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        let p: Retained<Pane> = unsafe { msg_send![super(this), initWithContentRect: nothing, styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, backing: NSBackingStoreType::Buffered, defer: false] };
        p.setOpaque(false);
        p.setBackgroundColor(Some(&NSColor::clearColor()));
        p.setHasShadow(false);
        p.setHidesOnDeactivate(false);
        // Above the menu bar, on every space, and not in full screen ones, which have their own.
        p.setLevel(NSStatusWindowLevel + 1);
        p.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
        unsafe { p.setReleasedWhenClosed(false) };
        p
    }
}

define_class!(
    /// Feels the pointer and the keys, and shows nothing.
    // SAFETY: NSView may be subclassed, and nothing here has a Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClaudeNonstopTouch"]
    struct Touch;

    impl Touch {
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(acceptsFirstResponder))]
        fn first_responder(&self) -> bool {
            true
        }
        #[unsafe(method(mouseEntered:))]
        fn entered(&self, _: &NSEvent) {
            at(Event::Move);
        }
        #[unsafe(method(mouseMoved:))]
        fn moved(&self, _: &NSEvent) {
            at(Event::Move);
        }
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, _: &NSEvent) {
            at(Event::Move);
        }
        #[unsafe(method(mouseExited:))]
        fn exited(&self, _: &NSEvent) {
            note(Event::Left);
        }
        #[unsafe(method(mouseDown:))]
        fn down(&self, _: &NSEvent) {
            at(Event::Press);
        }
        #[unsafe(method(mouseUp:))]
        fn up(&self, _: &NSEvent) {
            at(Event::Release);
        }
        #[unsafe(method(rightMouseUp:))]
        fn right_up(&self, _: &NSEvent) {
            at(Event::Menu);
        }
        #[unsafe(method(keyDown:))]
        fn key(&self, e: &NSEvent) {
            // Keys by their place on the keyboard: Escape, Tab, arrows, Return, Enter, Space.
            let shift = e.modifierFlags().contains(NSEventModifierFlags::Shift);
            match e.keyCode() {
                53 => note(Event::Key(Key::Close)),
                48 => note(Event::Key(if shift { Key::Back } else { Key::Next })),
                124 | 125 => note(Event::Key(Key::Next)),
                123 | 126 => note(Event::Key(Key::Back)),
                36 | 76 | 49 => note(Event::Key(Key::Use)),
                _ => {}
            }
        }
    }
);

define_class!(
    /// Hears what the system tells everybody, and what's picked from menus.
    // SAFETY: NSObject has no rules for its subclasses, and nothing here has a Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClaudeNonstopEars"]
    #[ivars = Cell<Option<usize>>]
    struct Ears;

    unsafe impl NSObjectProtocol for Ears {}

    impl Ears {
        #[unsafe(method(under:))]
        fn under(&self, _: &NSNotification) {
            note(Event::Under);
            // Its windows may still be on their way.
            later(400, Event::Under);
        }
        #[unsafe(method(screen:))]
        fn screen(&self, _: &NSNotification) {
            note(Event::Screen);
        }
        #[unsafe(method(still:))]
        fn still(&self, _: &NSNotification) {
            note(Event::Still(wants_still()));
        }
        #[unsafe(method(locked:))]
        fn locked(&self, _: &NSNotification) {
            note(Event::Locked(true));
        }
        #[unsafe(method(unlocked:))]
        fn unlocked(&self, _: &NSNotification) {
            note(Event::Locked(false));
            gate::door::look();
        }
        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            self.ivars().set(Some(item.tag() as usize));
        }
        #[unsafe(method(widget:))]
        fn widget(&self, _: Option<&AnyObject>) {
            let mtm = self.mtm();
            let right = NSApplication::sharedApplication(mtm).currentEvent().is_some_and(|e| e.r#type() == NSEventType::RightMouseUp || e.modifierFlags().contains(NSEventModifierFlags::Control));
            if right {
                at(Event::WidgetMenu);
            } else {
                note(Event::Widget { keyboard: false });
            }
        }
    }
);

define_class!(
    /// A button of the panel, for VoiceOver.
    // SAFETY: NSAccessibilityElement may be subclassed, and nothing here has a Drop.
    #[unsafe(super(NSAccessibilityElement))]
    #[thread_kind = AnyThread]
    #[name = "ClaudeNonstopPart"]
    #[ivars = usize]
    struct Part;

    impl Part {
        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            note(Event::Use(*self.ivars()));
            true
        }
    }
);

/// Where the pointer is now, in our own way of counting: from the top left of the main screen.
fn at(e: fn(f32, f32) -> Event) {
    let p = NSEvent::mouseLocation();
    let mtm = MainThreadMarker::new().expect("events come on the main thread");
    let (h, k) = main_screen(mtm).map_or((0.0, 1.0), |s| (s.frame().size.height, s.backingScaleFactor()));
    note(e((p.x * k) as f32, ((h - p.y) * k) as f32));
}

fn main_screen(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    // The first one has the menu bar. `mainScreen` is the one with the keyboard.
    NSScreen::screens(mtm).firstObject()
}

fn later(ms: u32, e: Event) {
    let e = Cell::new(Some(e));
    let block = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        if let Some(e) = e.take() {
            note(e);
        }
    });
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(ms as f64 / 1000.0, false, &block) };
}

fn wants_still() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() || NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

// ------------------------------------------------------------------ the desk

/// The open panel's layers.
struct Open {
    shape: Retained<CAShapeLayer>,
    mask: Retained<CAShapeLayer>,
    page: Retained<CALayer>,
    icons: Vec<Retained<CALayer>>,
    mark: Option<Retained<CALayer>>,
    before: Option<Retained<CALayer>>,
    edge: Edge,
    at: Area,
    window: Area,
    closed: Option<Area>,
}

struct Mac {
    mtm: MainThreadMarker,
    scale: f64,
    /// The closed notch, the panel, and the one that feels the pointer.
    notch: Retained<Pane>,
    panel: Retained<Pane>,
    touch: Retained<Pane>,
    view: Retained<Touch>,
    ears: Retained<Ears>,
    ground: Retained<CALayer>,
    icon: Retained<CALayer>,
    drawn: Option<Look>,
    open: Option<Open>,
    timers: HashMap<Timer, Retained<NSTimer>>,
    item: Option<Retained<NSStatusItem>>,
    item_icon: Retained<CALayer>,
}

/// Nothing glides to its new place by itself: what moves is said out loud.
fn at_once(work: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    work();
    CATransaction::commit();
}

/// The same spring as on the other systems.
fn spring(key: &str, s: Spring) -> Retained<CASpringAnimation> {
    let a = CASpringAnimation::animationWithKeyPath(Some(&NSString::from_str(key)));
    let w = std::f64::consts::TAU / s.period as f64;
    a.setMass(1.0);
    a.setStiffness(w * w);
    a.setDamping(2.0 * s.damping as f64 * w);
    a.setDuration(s.time() as f64);
    a
}

fn clear(l: &CALayer) {
    // Listed first: taking one out while going through them would skip the next.
    let all: Vec<Retained<CALayer>> = unsafe { l.sublayers() }.map(|a| a.to_vec()).unwrap_or_default();
    for s in all {
        s.removeFromSuperlayer();
    }
}

fn number(v: f64) -> Retained<NSNumber> {
    NSNumber::new_f64(v)
}

impl Mac {
    fn new(mtm: MainThreadMarker) -> Mac {
        let scale = main_screen(mtm).map_or(1.0, |s| s.backingScaleFactor());
        let ears: Retained<Ears> = unsafe { msg_send![super(Ears::alloc(mtm).set_ivars(Cell::new(None))), init] };
        let [notch, panel, touch] = [(), (), ()].map(|()| Pane::new(mtm));
        for p in [&notch, &panel] {
            p.setIgnoresMouseEvents(true);
            if let Some(v) = p.contentView() {
                v.setWantsLayer(true);
                if let Some(l) = v.layer() {
                    // Counted from the top, as everything here is.
                    l.setGeometryFlipped(true);
                }
            }
        }
        let view: Retained<Touch> = unsafe { msg_send![super(Touch::alloc(mtm).set_ivars(())), init] };
        let options = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, options, Some(&view), None) };
        view.addTrackingArea(&area);
        touch.setContentView(Some(&view));
        // Said out loud, this makes a window feel the pointer although it's clear.
        touch.setIgnoresMouseEvents(false);
        let (ground, icon) = (CALayer::layer(), CALayer::layer());
        if let Some(l) = notch.contentView().and_then(|v| v.layer()) {
            l.addSublayer(&ground);
            l.addSublayer(&icon);
        }
        Mac { mtm, scale, notch, panel, touch, view, ears, ground, icon, drawn: None, open: None, timers: HashMap::new(), item: None, item_icon: CALayer::layer() }
    }

    /// Our areas are counted in pixels from the top left, macOS's in points from the bottom left.
    fn frame(&self, a: Area) -> NSRect {
        let h = main_screen(self.mtm).map_or(0.0, |s| s.frame().size.height);
        let k = self.scale;
        NSRect::new(NSPoint::new(a.x as f64 / k, h - (a.y + a.h) as f64 / k), NSSize::new(a.w as f64 / k, a.h as f64 / k))
    }

    /// Puts a picture on a layer, its corner at this pixel.
    fn put(&self, l: &CALayer, b: &Bitmap, x: f64, y: f64) {
        let k = self.scale;
        l.setContentsScale(k);
        l.setFrame(CGRect::new(CGPoint::new(x / k, y / k), CGSize::new(b.w as f64 / k, b.h as f64 / k)));
        let i = image(b);
        unsafe { l.setContents(i.as_deref().map(object)) };
    }

    /// An icon that Core Animation moves by itself, for as long as it's seen.
    fn play(&self, l: &CALayer, s: &Strip, x: f64, y: f64) {
        l.removeAllAnimations();
        self.put(l, &s.frames[0], x + s.x as f64, y + s.y as f64);
        if s.frames.len() > 1 {
            let images: Vec<CFRetained<CGImage>> = s.frames.iter().filter_map(image).collect();
            let objects: Vec<&AnyObject> = images.iter().map(|i| object(&**i)).collect();
            let a = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("contents")));
            unsafe {
                a.setValues(Some(&NSArray::from_slice(&objects)));
                a.setCalculationMode(kCAAnimationDiscrete);
            }
            a.setDuration(s.frames.len() as f64 / STEPS_A_SECOND as f64);
            a.setRepeatCount(f32::INFINITY);
            l.addAnimation_forKey(&a, Some(ns_string!("moves")));
        }
    }

    fn icons_of(&mut self, page: &Panel, moving: bool) {
        let k = self.scale as f32;
        let Some(mut o) = self.open.take() else { return };
        for l in o.icons.drain(..) {
            l.removeFromSuperlayer();
        }
        for i in &page.icons {
            let l = CALayer::layer();
            self.play(&l, &strip(i.state, (i.x, i.y), i.size, k, moving), 0.0, 0.0);
            o.page.addSublayer(&l);
            o.icons.push(l);
        }
        self.open = Some(o);
    }

    /// From one shape to another, on the shape itself and on what it lets through.
    fn morph(o: &Open, from: &Area, to: &Area, s: Option<Spring>, round: (f64, f64), k: f64) {
        let path = |a: &Area, r: f64| notch(o.edge, ((a.x - o.window.x) as f64 / k, (a.y - o.window.y) as f64 / k), (a.w as f64 / k, a.h as f64 / k), r);
        let (a, b) = (path(from, round.0), path(to, round.1));
        for l in [&o.shape, &o.mask] {
            l.setPath(Some(&b));
            if let Some(s) = s {
                let m = spring("path", s);
                unsafe { m.setFromValue(Some(object(&*a))) };
                l.addAnimation_forKey(&m, Some(ns_string!("grows")));
            }
        }
    }
    /// Fades within a part of the movement.
    fn fade(l: &CALayer, from: f64, to: f64, s: Option<Spring>, (start, end): (f64, f64)) {
        l.setOpacity(to as f32);
        if let Some(s) = s {
            let whole = s.period as f64 * 0.7;
            let a = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
            let steps = [number(from), number(from), number(to), number(to)];
            let times = [number(0.0), number(start), number(end), number(1.0)];
            unsafe {
                a.setValues(Some(&NSArray::from_slice(&steps.each_ref().map(|n| object(&**n)))));
            }
            a.setKeyTimes(Some(&NSArray::from_retained_slice(&times)));
            a.setDuration(whole);
            l.addAnimation_forKey(&a, Some(ns_string!("fades")));
        }
    }
}

impl Desk for Mac {
    /// An app, by its process.
    type Window = i32;

    fn screen(&self) -> Screen {
        let Some(s) = main_screen(self.mtm) else { return Screen { scale: 1.0, ..Default::default() } };
        let k = s.backingScaleFactor();
        let (f, v) = (s.frame(), s.visibleFrame());
        let px = |x: f64, y: f64, w: f64, h: f64| Area::new((x * k) as f32, (y * k) as f32, (w * k) as f32, (h * k) as f32);
        let all = px(0.0, 0.0, f.size.width, f.size.height);
        // Over the menu bar, whose middle is empty, but never over the Dock.
        let free = px(v.origin.x - f.origin.x, 0.0, v.size.width, f.size.height - (v.origin.y - f.origin.y));
        let top = s.safeAreaInsets().top;
        let camera = (top > 0.0).then(|| {
            let (l, r) = (s.auxiliaryTopLeftArea(), s.auxiliaryTopRightArea());
            let x = l.origin.x + l.size.width - f.origin.x;
            px(x, 0.0, r.origin.x - f.origin.x - x, top)
        });
        Screen { all, free, scale: k as f32, camera: camera.filter(|c| c.w > 0.0) }
    }

    fn timer(&mut self, t: Timer, ms: u32) {
        self.no_timer(t);
        let block = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| note(Event::Timer(t)));
        let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(ms as f64 / 1000.0, false, &block) };
        // Wakes together with others where a moment doesn't matter.
        timer.setTolerance(if ms > 1000 { ms as f64 / 10_000.0 } else { 0.0 });
        self.timers.insert(t, timer);
    }
    fn no_timer(&mut self, t: Timer) {
        if let Some(t) = self.timers.remove(&t) {
            t.invalidate();
        }
    }

    fn closed(&mut self, look: &Look, gently: bool) {
        self.scale = look.scale as f64;
        let halo = HALO * look.scale;
        let place = if look.shown == Shown::Thin { look.thin } else { look.icons };
        let was = self.drawn.as_ref().map(|l| l.shown);
        if look.shown == Shown::Nothing {
            self.icon.removeAllAnimations();
            self.notch.orderOut(None);
            self.drawn = Some(look.clone());
            return;
        }
        let at = Area::new(place.x - halo, place.y - halo, place.w + 2.0 * halo, place.h + 2.0 * halo);
        self.notch.setFrame_display(self.frame(at), false);
        let left = (look.left.0 as f32, look.left.1 as f32);
        at_once(|| {
            if look.shown == Shown::Thin {
                self.put(&self.ground, &draw::thin(look.state, look.edge, left.0.max(1.0), look.scale), 0.0, 0.0);
                self.icon.removeAllAnimations();
                self.icon.setHidden(true);
            } else {
                self.put(&self.ground, &draw::closed(look.state, look.edge, left, look.number.as_deref(), look.scale), 0.0, 0.0);
                self.icon.setHidden(false);
                let same = |l: &Look| (l.state, l.edge, l.moving, l.scale.to_bits(), l.number.clone(), l.shown == Shown::Thin || l.shown == Shown::Nothing);
                if self.drawn.as_ref().is_none_or(|l| same(l) != same(look)) {
                    let (p, _, _) = draw::closed_places(look.edge, look.number.as_deref());
                    self.play(&self.icon, &strip(look.state, (p.0 + HALO, p.1 + HALO), 15.0, look.scale, look.moving), 0.0, 0.0);
                }
            }
        });
        if gently && was.is_some_and(|w| w != look.shown) && look.shown != Shown::Open {
            if let Some(l) = self.notch.contentView().and_then(|v| v.layer()) {
                Mac::fade(&l, 0.0, 1.0, Some(CLOSE), (0.1, 0.7));
            }
        }
        self.notch.orderFrontRegardless();
        self.drawn = Some(look.clone());
    }

    fn open(&mut self, o: Opening) {
        self.scale = o.scale as f64;
        let k = self.scale;
        let room = (SHADOW * o.scale).round();
        let window = Area::new(o.open.x - room, o.open.y - room, o.open.w + 2.0 * room, o.open.h + 2.0 * room);
        self.panel.setFrame_display(self.frame(window), false);
        let Some(root) = self.panel.contentView().and_then(|v| v.layer()) else { return };
        let (shape, mask, inside, page) = (CAShapeLayer::new(), CAShapeLayer::new(), CALayer::layer(), CALayer::layer());
        let whole = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(window.w as f64 / k, window.h as f64 / k));
        let before = o.closed.as_ref().map(|_| CALayer::layer());
        at_once(|| {
            clear(&root);
            for l in [&*shape as &CALayer, &mask, &inside] {
                l.setFrame(whole);
            }
            shape.setFillColor(Some(&NSColor::blackColor().CGColor()));
            shape.setShadowColor(Some(&NSColor::blackColor().CGColor()));
            shape.setShadowOpacity(0.45);
            shape.setShadowRadius(26.0);
            shape.setShadowOffset(CGSize::new(0.0, 12.0));
            root.addSublayer(&shape);
            self.put(&page, &o.page.bitmap, room as f64, room as f64);
            inside.addSublayer(&page);
            root.addSublayer(&inside);
            if o.closed.is_some() {
                unsafe { inside.setMask(Some(&mask)) };
            } else {
                // The widget's panel brings its own ground.
                shape.setFillColor(None);
            }
            if let (Some(b), Some((at, picture))) = (&before, &o.closed) {
                let halo = HALO * o.scale;
                self.put(b, picture, (at.x - window.x - halo) as f64, (at.y - window.y - halo) as f64);
                root.addSublayer(b);
            }
        });
        let open = Open { shape, mask, page, icons: Vec::new(), mark: None, before, edge: o.edge, at: o.open, window, closed: o.closed.as_ref().map(|c| c.0) };
        let s = o.gently.then_some(OPEN);
        at_once(|| {
            if let Some(from) = &open.closed {
                Mac::morph(&open, from, &open.at, s, (12.0, 24.0), k);
                Mac::fade(&open.page, 0.0, 1.0, s, (0.35, 0.8));
            } else {
                Mac::fade(&open.page, 0.0, 1.0, s, (0.0, 0.6));
            }
            if let Some(b) = &open.before {
                Mac::fade(b, 1.0, 0.0, s, (0.0, 0.2));
            }
        });
        self.open = Some(open);
        let (page, moving) = (o.page, o.moving);
        at_once(|| self.icons_of(page, moving));
        self.panel.orderFrontRegardless();
        if self.open.as_ref().is_some_and(|o| o.closed.is_some()) {
            // Covered from now on, so its icon can rest.
            self.icon.removeAllAnimations();
        }
    }
    fn page(&mut self, page: &Panel, moving: bool) {
        at_once(|| {
            if let Some(o) = &self.open {
                let i = image(&page.bitmap);
                unsafe { o.page.setContents(i.as_deref().map(object)) };
            }
            self.icons_of(page, moving);
        });
    }
    fn mark(&mut self, mark: Option<(Bitmap, f32, f32)>) {
        let Some(mut o) = self.open.take() else { return };
        at_once(|| {
            if let Some(l) = o.mark.take() {
                l.removeFromSuperlayer();
            }
            if let Some((b, x, y)) = mark {
                let l = CALayer::layer();
                self.put(&l, &b, x as f64 * self.scale, y as f64 * self.scale);
                o.page.addSublayer(&l);
                o.mark = Some(l);
            }
        });
        self.open = Some(o);
        let hand = self.open.as_ref().is_some_and(|o| o.mark.is_some());
        if hand { NSCursor::pointingHandCursor() } else { NSCursor::arrowCursor() }.set();
    }
    fn shut(&mut self, to: Option<Area>, gently: bool) -> u32 {
        let Some(o) = &self.open else { return 0 };
        let s = gently.then_some(CLOSE);
        at_once(|| {
            Mac::fade(&o.page, 1.0, 0.0, s, (0.1, 0.5));
            if let Some(to) = to.or(o.closed) {
                Mac::morph(o, &o.at, &to, s, (24.0, 12.0), self.scale);
            }
        });
        // The closed notch's icon rested while it was covered.
        self.drawn = None;
        if gently { (CLOSE.time() * 1000.0) as u32 + 40 } else { 0 }
    }
    fn gone(&mut self) {
        self.panel.orderOut(None);
        if self.open.take().is_some() {
            if let Some(l) = self.panel.contentView().and_then(|v| v.layer()) {
                clear(&l);
            }
        }
        NSCursor::arrowCursor().set();
    }

    fn touch(&mut self, at: Option<Area>, _panel: bool) {
        match at {
            Some(a) => {
                self.touch.setFrame_display(self.frame(a), false);
                self.touch.orderFrontRegardless();
            }
            None => self.touch.orderOut(None),
        }
    }
    fn follow(&mut self, at: Area) {
        let halo = HALO * self.scale as f32;
        let f = self.frame(Area::new(at.x - halo, at.y - halo, at.w + 2.0 * halo, at.h + 2.0 * halo));
        self.notch.setFrameOrigin(f.origin);
    }

    fn widget(&mut self, w: Option<&Wish>) {
        let Some(w) = w else {
            if let Some(i) = self.item.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&i);
            }
            return;
        };
        let item = self.item.get_or_insert_with(|| {
            let i = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
            if let Some(b) = i.button(self.mtm) {
                unsafe {
                    b.setTarget(Some(&self.ears));
                    b.setAction(Some(sel!(widget:)));
                }
                b.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
                b.setWantsLayer(true);
                if let Some(l) = b.layer() {
                    l.addSublayer(&self.item_icon);
                }
            }
            i
        });
        let Some(b) = item.button(self.mtm) else { return };
        // The menu bar is lower than a taskbar: everything in it is smaller by that much.
        let bar = NSStatusBar::systemStatusBar().thickness();
        let shrink = (bar / widget_height()).min(1.0);
        let k = self.scale;
        let all = w.view.picture((k * shrink) as f32);
        let halo = (notch_core::widget::HALO as f64 * k * shrink).round() as usize;
        let (iw, ih) = (all.w.saturating_sub(2 * halo).max(1), all.h.saturating_sub(2 * halo).max(1));
        let px = (0..ih).flat_map(|y| all.px[(y + halo) * all.w + halo..][..iw].iter().copied()).collect();
        if let Some(i) = image(&Bitmap { w: iw, h: ih, px }) {
            let size = NSSize::new(iw as f64 / k, ih as f64 / k);
            let picture = NSImage::initWithCGImage_size(NSImage::alloc(), &i, size);
            b.setImage(Some(&picture));
        }
        b.setToolTip(Some(&NSString::from_str(&w.words)));
        b.setAccessibilityLabel(Some(&NSString::from_str(&w.words)));
        at_once(|| {
            match w.view.icon() {
                Some((x, y, size)) => {
                    let s = strip(w.view.state, (x, y), size, (k * shrink) as f32, w.moving);
                    let bounds = b.bounds();
                    // The picture stands in the middle of the button.
                    let (dx, dy) = ((bounds.size.width * k - iw as f64) / 2.0, (bounds.size.height * k - ih as f64) / 2.0);
                    self.item_icon.setHidden(false);
                    self.play(&self.item_icon, &s, dx.max(0.0), dy.max(0.0));
                }
                None => {
                    self.item_icon.removeAllAnimations();
                    self.item_icon.setHidden(true);
                }
            }
        });
    }
    fn widget_at(&self) -> Option<Area> {
        let f = self.item.as_ref()?.button(self.mtm)?.window()?.frame();
        let h = main_screen(self.mtm)?.frame().size.height;
        let k = self.scale;
        Some(Area::new((f.origin.x * k) as f32, ((h - f.origin.y - f.size.height) * k) as f32, (f.size.width * k) as f32, (f.size.height * k) as f32))
    }

    fn under(&mut self, at: Area) -> (bool, bool) {
        let Some(s) = main_screen(self.mtm) else { return (false, false) };
        let (k, frame) = (s.backingScaleFactor(), s.frame());
        let bar = frame.size.height - (s.visibleFrame().origin.y - frame.origin.y + s.visibleFrame().size.height);
        let me = std::process::id() as i32;
        let mut covered = false;
        let mut full = false;
        for (i, w) in windows().into_iter().filter(|w| w.owner != me).enumerate() {
            // Counted from the top left in points, as this list has it.
            let whole = w.at.size.width >= frame.size.width - 1.0 && w.at.size.height >= frame.size.height - 1.0 && w.at.origin.y <= 0.5;
            full |= i == 0 && whole;
            let a = Area::new((w.at.origin.x * k) as f32, (w.at.origin.y * k) as f32, (w.at.size.width * k) as f32, (w.at.size.height * k) as f32);
            // The menu bar is above every window, and the notch hangs only a hair below it.
            covered |= a.touches(&at) && (at.y > 0.5 || w.at.origin.y < bar - 1.0);
        }
        (covered, full)
    }
    fn front(&self) -> Option<i32> {
        NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier())
    }
    fn find(&self, pid: u32) -> Option<i32> {
        unix::family(pid).into_iter().map(|p| p as i32).find(|p| NSRunningApplication::runningApplicationWithProcessIdentifier(*p).is_some_and(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular))
    }
    fn raise(&mut self, w: i32) {
        if let Some(a) = NSRunningApplication::runningApplicationWithProcessIdentifier(w) {
            a.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
        }
    }
    fn keyboard(&mut self, take: bool) {
        self.touch.ivars().set(take);
        if take {
            self.touch.makeKeyAndOrderFront(None);
            self.touch.makeFirstResponder(Some(&self.view));
        } else {
            // The app that was in front never lost its place, so the keyboard is its again.
            self.touch.orderOut(None);
        }
    }
    fn menu(&mut self, x: f32, y: f32, items: Vec<(String, bool)>) {
        let menu = NSMenu::new(self.mtm);
        for (i, (text, on)) in items.iter().enumerate() {
            if text.is_empty() {
                menu.addItem(&NSMenuItem::separatorItem(self.mtm));
                continue;
            }
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(self.mtm), &NSString::from_str(text), Some(sel!(pick:)), ns_string!("")) };
            unsafe { item.setTarget(Some(&self.ears)) };
            item.setTag(i as isize);
            item.setState(if *on { NSControlStateValueOn } else { NSControlStateValueOff });
            menu.addItem(&item);
        }
        self.ears.ivars().set(None);
        let f = self.frame(Area::new(x, y, 0.0, 0.0));
        // Stays here until something is picked or the menu is closed.
        menu.popUpMenuPositioningItem_atLocation_inView(None, f.origin, None);
        note(Event::Picked(self.ears.ivars().take()));
    }
}

fn widget_height() -> f64 {
    notch_core::widget::H as f64
}

struct Seen {
    at: CGRect,
    owner: i32,
}
/// The ordinary windows on the screen, the front one first. Only where they are and whose.
fn windows() -> Vec<Seen> {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, 0) else { return Vec::new() };
    let list: CFRetained<CFArray<CFDictionary<CFString, objc2_core_foundation::CFType>>> = unsafe { CFRetained::cast_unchecked(list) };
    let num = |d: &CFDictionary<CFString, objc2_core_foundation::CFType>, k: &str| d.get(&CFString::from_str(k)).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_i32());
    list.iter().filter_map(|d| {
        if num(&d, "kCGWindowLayer") != Some(0) {
            return None;
        }
        let mut at = CGRect::ZERO;
        let bounds = d.get(&CFString::from_str("kCGWindowBounds"))?.downcast::<CFDictionary>().ok()?;
        unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut at) }.then_some(())?;
        Some(Seen { at, owner: num(&d, "kCGWindowOwnerPID")? })
    }).collect()
}

/// Each element of the open panel as VoiceOver sees it.
fn tell_screen_readers(app: &App<Mac, WallClock>) {
    let (elements, at, k) = app.elements();
    let names: Vec<String> = elements.iter().map(|e| format!("{}{}{}{}", e.name, e.on, e.x, e.y)).collect();
    if TOLD.with_borrow(|t| *t == names) {
        return;
    }
    let desk = &app.desk;
    let part = |(i, e): (usize, &Element)| {
        let p: Retained<Part> = unsafe { msg_send![super(Part::alloc().set_ivars(i)), init] };
        let f = desk.frame(Area::new(at.x + e.x * k, at.y + e.y * k, e.w * k, e.h * k));
        p.setAccessibilityFrame(f);
        p.setAccessibilityLabel(Some(&NSString::from_str(&e.name)));
        let role = unsafe { match e.role {
            Role::Button => NSAccessibilityButtonRole,
            Role::Switch => NSAccessibilityCheckBoxRole,
            Role::Link => NSAccessibilityLinkRole,
            Role::Text => NSAccessibilityStaticTextRole,
        } };
        p.setAccessibilityRole(Some(role));
        if e.role == Role::Switch {
            unsafe { p.setAccessibilityValue(Some(&number(if e.on { 1.0 } else { 0.0 }))) };
        }
        unsafe { p.setAccessibilityParent(Some(&desk.view)) };
        p
    };
    let parts: Vec<Retained<Part>> = elements.iter().enumerate().map(part).collect();
    let objects: Vec<&AnyObject> = parts.iter().map(|p| -> &AnyObject { p }).collect();
    unsafe { desk.view.setAccessibilityChildren(Some(&NSArray::from_slice(&objects))) };
    TOLD.with_borrow_mut(|t| *t = names);
}

// ------------------------------------------------------------------ the shortcut: Control + Option + C

/// Carbon's shortcuts need no permission, unlike everything that listens to the keyboard.
mod carbon {
    use std::ffi::c_void;
    #[repr(C)]
    pub struct Kind {
        pub class: u32,
        pub kind: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Id {
        pub signature: u32,
        pub id: u32,
    }
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        pub fn GetApplicationEventTarget() -> *mut c_void;
        pub fn InstallEventHandler(target: *mut c_void, handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32, count: usize, kinds: *const Kind, data: *mut c_void, out: *mut *mut c_void) -> i32;
        pub fn RegisterEventHotKey(key: u32, modifiers: u32, id: Id, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    }
}

fn shortcut() {
    extern "C" fn pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
        note(Event::Shortcut);
        0
    }
    // 'keyb', pressed; C on the keyboard; Control and Option.
    let kind = carbon::Kind { class: 0x6B65_7962, kind: 5 };
    let mut out = std::ptr::null_mut();
    unsafe {
        let target = carbon::GetApplicationEventTarget();
        carbon::InstallEventHandler(target, pressed, 1, &kind, std::ptr::null_mut(), &mut out);
        carbon::RegisterEventHotKey(8, 0x1000 | 0x0800, carbon::Id { signature: 0x636E_7374, id: 1 }, target, 0, &mut out);
    }
}

fn browse(url: &str) {
    let _ = std::process::Command::new("open").arg(url).spawn();
}

pub fn run(options: Options) -> i32 {
    if options.quit {
        unix::knock(b"q");
        return 0;
    }
    if options.replace {
        unix::knock(b"q");
    } else if options.open && options.demo.is_none() && unix::knock(b"o") {
        return 0;
    }
    let live = options.demo.is_none();
    let door = if live {
        match unix::claim(Duration::from_secs(if options.replace { 10 } else { 2 })) {
            Some(d) => Some(d),
            None => return 0,
        }
    } else {
        None
    };
    let Some(mtm) = MainThreadMarker::new() else { return 1 };
    text::use_system_fonts(unix::find_font);
    let ns = NSApplication::sharedApplication(mtm);
    // No icon in the Dock, and no menu bar of its own.
    ns.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let desk = Mac::new(mtm);
    let ears = desk.ears.clone();
    let hear = |center: &NSNotificationCenter, what: &NSString, how| unsafe { center.addObserver_selector_name_object(&ears, how, Some(what), None) };
    unsafe {
        let ws = NSWorkspace::sharedWorkspace().notificationCenter();
        hear(&ws, NSWorkspaceDidActivateApplicationNotification, sel!(under:));
        hear(&ws, NSWorkspaceActiveSpaceDidChangeNotification, sel!(under:));
        hear(&ws, NSWorkspaceScreensDidSleepNotification, sel!(locked:));
        hear(&ws, NSWorkspaceScreensDidWakeNotification, sel!(unlocked:));
        hear(&ws, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification, sel!(still:));
        let here = NSNotificationCenter::defaultCenter();
        hear(&here, NSApplicationDidChangeScreenParametersNotification, sel!(screen:));
        hear(&here, objc2_foundation::NSProcessInfoPowerStateDidChangeNotification, sel!(still:));
        let all = NSDistributedNotificationCenter::defaultCenter();
        hear(&all, ns_string!("com.apple.screenIsLocked"), sel!(locked:));
        hear(&all, ns_string!("com.apple.screenIsUnlocked"), sel!(unlocked:));
    }
    shortcut();
    let mut app = App::new(desk, WallClock, options, wants_still());
    app.open_app = || crate::desk::open_app_or(browse);
    app.start();
    APP.with_borrow_mut(|a| *a = Some(app));
    if live {
        unix::follow(send);
    }
    if let Some(d) = door {
        unix::listen(d, send);
    }
    ns.run();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_keeps_its_number_of_points_so_it_can_grow() {
        for edge in [Edge::Top, Edge::Left, Edge::Right, Edge::Bottom] {
            let (a, b) = (notch(edge, (0.0, 0.0), (72.0, 28.0), 12.0), notch(edge, (10.0, 0.0), (372.0, 440.0), 24.0));
            assert_eq!(shapes::points(&a), shapes::points(&b));
        }
    }

    #[test]
    fn pictures_become_the_systems_own() {
        let b = draw::closed(notch_core::model::State::Working, Edge::Top, (80.0, 60.0), None, 2.0);
        let i = image(&b).unwrap();
        assert_eq!((CGImage::width(Some(&i)), CGImage::height(Some(&i))), (b.w, b.h));
    }
}
