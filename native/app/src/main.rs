//! The window of claude-nonstop: the gateway's own page with a title bar of its own and the
//! desktop showing through, and no browser around it. It lives only while it's open. Closing it
//! ends the program; the gateway, the notch and the widget go on by themselves.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod one;
mod place;
mod start;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

use std::time::{Duration, Instant};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{ResizeDirection, Window, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

/// What happens outside the window's own thread, or in the page.
#[derive(Debug)]
pub enum Do {
    /// The gateway answered: this is a link to its page that works once.
    Open { link: String, origin: String },
    /// It didn't, for ten seconds: why, in plain words.
    Trouble(String),
    /// Somebody opened the app again.
    Front,
    /// claude-nonstop is being removed.
    Leave,
    /// A button in the page's title bar.
    Page(String),
}

/// One line in claude-nonstop's own log. Never an address with a link in it.
pub fn log(message: &str) {
    use std::io::Write;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(gate::home().join("app.log")) {
        let _ = writeln!(f, "{now} {message}");
    }
}

/// Asks the gateway for a link, starting it first when nothing answers. Somebody is looking at
/// the window meanwhile, so it asks a few times a second, but for ten seconds at most.
fn fetch(tell: EventLoopProxy<Do>) {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let from = Instant::now();
        let mut started = false;
        let mut refused = None;
        loop {
            if let Some(a) = gate::address() {
                match a.request("POST", "/api/app-link", "{}") {
                    Ok((200, body)) => {
                        let link = notch_core::json::Json::parse(&body).and_then(|j| j.get("url").text().map(str::to_string));
                        // Only ever this computer's own page.
                        if let Some(link) = link.filter(|l| l.starts_with(&format!("{}/", a.origin()))) {
                            let _ = tell.send_event(Do::Open { link, origin: a.origin() });
                            return;
                        }
                        refused = Some("The gateway's answer made no sense. An update may have gone wrong: install claude-nonstop again.".to_string());
                    }
                    Ok((status, _)) => refused = Some(format!("The gateway turned the app away (error {status}). Restart it with: claude-nonstop service install")),
                    Err(_) => refused = None,
                }
            }
            if !started && refused.is_none() {
                started = true;
                if let Err(e) = gate::start() {
                    log(&format!("couldn't start the gateway: {e}"));
                    let _ = tell.send_event(Do::Trouble("The gateway isn't running, and the claude-nonstop command to start it wasn't found. Install claude-nonstop again.".into()));
                    return;
                }
            }
            if from.elapsed() > Duration::from_secs(10) {
                let why = refused.unwrap_or_else(|| "The gateway doesn't answer. Another program may be using its port. The file gateway.log in the .claude-nonstop folder says more.".into());
                let _ = tell.send_event(Do::Trouble(why));
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

/// What the page is told before anything else in it runs. Only two things: which kind of window
/// it's in, and how to press the four buttons of a title bar.
fn hello(kind: &str) -> String {
    format!(
        r#"(function () {{
  if (location.hostname !== '127.0.0.1' && location.protocol !== 'data:' && location.href !== 'about:blank') return;
  var tell = window.ipc.postMessage.bind(window.ipc);
  Object.defineProperty(window, '__CN_WINDOW__', {{ value: '{kind}' }});
  Object.defineProperty(window, '__CN_INVOKE__', {{ value: function (what) {{ tell(String(what)); }} }});
}})();"#
    )
}

/// Whether the window may go there by itself: the gateway's page, and nothing else.
fn stays(url: &str, origin: Option<&str>) -> bool {
    url == "about:blank" || url.starts_with("data:text/html") || origin.is_some_and(|o| url.strip_prefix(o).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

/// Links that lead out open in the person's browser, and only real web pages do.
fn outside(url: &str) -> bool {
    url.starts_with("https://")
}

fn main() {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    match asked.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["--version"] => return println!("claude-nonstop-app {}", env!("CARGO_PKG_VERSION")),
        ["--quit"] => return one::leave(),
        #[cfg(windows)]
        ["--start-menu", how @ ("on" | "off")] => {
            if let Err(e) = win::start_menu(how == "on") {
                log(&format!("the Start menu entry: {e}"));
                std::process::exit(1);
            }
            return;
        }
        _ => {
            eprintln!("claude-nonstop-app: it only knows --version and --quit");
            std::process::exit(2);
        }
    }
    // One window only: a second start brings the first one forward.
    let Some(mine) = one::claim() else { return };
    let events = EventLoopBuilder::<Do>::with_user_event().build();
    let tell = events.create_proxy();
    mine.listen(tell.clone());

    let kept = place::load();
    let kind = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" };
    let builder = kept.on(WindowBuilder::new().with_title("claude-nonstop").with_visible(false).with_min_inner_size(tao::dpi::LogicalSize::new(720.0, 520.0)), &events);
    let window = match dressed(builder).build(&events) {
        Ok(w) => w,
        Err(e) => return log(&format!("couldn't open the window: {e}")),
    };
    #[cfg(windows)]
    let mut frame = win::Frame::new(&window);
    #[cfg(target_os = "macos")]
    mac::dress(&window);

    // Seen at once. The page needs a moment longer.
    window.set_visible(true);
    window.set_focus();

    // Its settings and cache live in claude-nonstop's own folder, and go with it.
    let mut context = WebContext::new(Some(gate::home().join("app-data")));
    let origin = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let (allowed, from_page) = (origin.clone(), tell.clone());
    let clear = cfg!(windows) || cfg!(target_os = "macos") || start::shows_through();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_transparent(clear)
        .with_initialization_script(hello(kind))
        .with_html(start::page(None))
        .with_accept_first_mouse(true)
        .with_back_forward_navigation_gestures(false)
        .with_hotkeys_zoom(true)
        .with_navigation_handler(move |url| {
            let ok = stays(&url, allowed.lock().unwrap().as_deref());
            if !ok && outside(&url) {
                start::browse(&url);
            }
            ok
        })
        .with_new_window_req_handler(|url, _| {
            if outside(&url) {
                start::browse(&url);
            }
            wry::NewWindowResponse::Deny
        })
        .with_download_started_handler(|_, _| false)
        .with_ipc_handler(move |r| {
            let _ = from_page.send_event(Do::Page(r.body().clone()));
        });
    #[cfg(windows)]
    let view = {
        use wry::{ScrollBarStyle, WebViewBuilderExtWindows};
        // Over the page, not beside it: the window's buttons belong in the corner.
        view.with_scroll_bar_style(ScrollBarStyle::FluentOverlay)
    };
    #[cfg(not(target_os = "linux"))]
    let view = view.build(&window);
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        view.build_gtk(window.default_vbox().expect("the window has a box"))
    };
    let view = match view {
        Ok(v) => v,
        Err(e) => {
            // Windows 10 can be without its web view. The page still opens in the browser.
            log(&format!("couldn't show the page: {e}"));
            return start::fall_back();
        }
    };
    let _ = view.focus();
    fetch(tell.clone());

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(Do::Open { link, origin: o }) => {
                *origin.lock().unwrap() = Some(o);
                if let Err(e) = view.load_url(&link) {
                    log(&format!("couldn't open the page: {e}"));
                }
            }
            Event::UserEvent(Do::Trouble(why)) => {
                let _ = view.load_html(&start::page(Some(&why)));
            }
            Event::UserEvent(Do::Front) => front(&window),
            Event::UserEvent(Do::Leave) => *flow = ControlFlow::Exit,
            Event::UserEvent(Do::Page(what)) => match what.as_str() {
                "minimize" => window.set_minimized(true),
                "toggle_maximize" => window.set_maximized(!window.is_maximized()),
                "drag" => {
                    let _ = window.drag_window();
                }
                "resize_top" => {
                    let _ = window.drag_resize_window(ResizeDirection::North);
                }
                "again" => {
                    let _ = view.load_html(&start::page(None));
                    fetch(tell.clone());
                }
                "close" => {
                    place::save(&window);
                    *flow = ControlFlow::Exit;
                }
                _ => {}
            },
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                place::save(&window);
                *flow = ControlFlow::Exit;
            }
            #[cfg(windows)]
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => frame.sized(size.width, size.height),
            _ => {}
        }
        let _ = &view;
    });
}

fn front(window: &Window) {
    if window.is_minimized() {
        window.set_minimized(false);
    }
    window.set_visible(true);
    window.set_focus();
}

/// The window's clothes on each system: no title bar of its own, since the page draws one.
fn dressed(b: WindowBuilder) -> WindowBuilder {
    #[cfg(windows)]
    let b = {
        use tao::platform::windows::WindowBuilderExtWindows;
        b.with_decorations(false).with_transparent(true).with_undecorated_shadow(true).with_window_classname(win::CLASS)
    };
    #[cfg(target_os = "macos")]
    let b = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        b.with_transparent(true).with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true)
    };
    #[cfg(target_os = "linux")]
    let b = b.with_decorations(false).with_transparent(start::shows_through());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_nowhere_but_to_the_gateway() {
        let o = Some("http://127.0.0.1:43117");
        assert!(stays("http://127.0.0.1:43117/", o) && stays("http://127.0.0.1:43117/auth?l=x", o) && stays("about:blank", None));
        for url in ["http://127.0.0.1:431170/", "http://127.0.0.1:43118/", "http://127.0.0.1:43117.evil.example/", "https://claude.ai/", "file:///c:/", "http://localhost:43117/"] {
            assert!(!stays(url, o), "{url}");
        }
        assert!(!stays("http://127.0.0.1:43117/", None));
        assert!(outside("https://claude.ai/") && !outside("http://x/") && !outside("file:///c:/") && !outside("claude://x"));
    }

    #[test]
    fn the_page_learns_only_what_it_needs() {
        let s = hello("windows");
        assert!(s.contains("127.0.0.1") && s.contains("__CN_INVOKE__") && !s.contains("token"));
    }
}
