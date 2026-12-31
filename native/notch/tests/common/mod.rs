//! A stand-in for the gateway, and the notch running against it in a folder of its own.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const NOTCH: &str = env!("CARGO_BIN_EXE_claude-nonstop-notch");
static COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
pub struct Gateway {
    pub asked: Arc<Mutex<Vec<String>>>,
    streams: Arc<Mutex<Vec<TcpStream>>>,
    now: Arc<Mutex<String>>,
    closed: Arc<Mutex<bool>>,
    pub port: u16,
}

impl Gateway {
    pub fn start(snapshot: &str) -> Gateway {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let g = Gateway { asked: Default::default(), streams: Default::default(), now: Arc::new(Mutex::new(snapshot.into())), closed: Default::default(), port: l.local_addr().unwrap().port() };
        let me = g.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                if *me.closed.lock().unwrap() {
                    return;
                }
                let me = me.clone();
                std::thread::spawn(move || me.answer(s));
            }
        });
        g
    }
    fn answer(&self, mut s: TcpStream) {
        let mut b = Vec::new();
        let mut one = [0u8; 4096];
        // The head, then as much body as it says.
        let end = loop {
            match s.read(&mut one) {
                Ok(0) | Err(_) => return,
                Ok(n) => b.extend_from_slice(&one[..n]),
            }
            if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let head = String::from_utf8_lossy(&b[..end]).into_owned();
        let long: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0);
        while b.len() < end + long {
            match s.read(&mut one) {
                Ok(0) | Err(_) => return,
                Ok(n) => b.extend_from_slice(&one[..n]),
            }
        }
        let line = head.lines().next().unwrap_or("").to_string();
        assert!(head.contains("Authorization: Bearer test-token"), "every request carries the token");
        if line.contains("/api/events") {
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {}\n\n", self.now.lock().unwrap());
            self.streams.lock().unwrap().push(s);
            return;
        }
        self.asked.lock().unwrap().push(format!("{} {}", line.trim_end_matches(" HTTP/1.0"), String::from_utf8_lossy(&b[end..])));
        let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{{\"ok\":true,\"url\":\"http://127.0.0.1:{}/auth?l=x\"}}", self.port);
    }
    pub fn send(&self, snapshot: &str) {
        *self.now.lock().unwrap() = snapshot.into();
        for s in self.streams.lock().unwrap().iter_mut() {
            let _ = write!(s, "data: {snapshot}\n\n");
        }
    }
    pub fn stop(&self) {
        *self.closed.lock().unwrap() = true;
        self.streams.lock().unwrap().clear();
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
    pub fn watchers(&self) -> usize {
        self.streams.lock().unwrap().len()
    }
}

pub struct Notch {
    pub child: Child,
    pub home: PathBuf,
}

pub fn home() -> PathBuf {
    let d = std::env::temp_dir().join(format!("claude-nonstop notch test {} {}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn tell(home: &std::path::Path, g: &Gateway) {
    // Written aside and renamed, the way the gateway does it.
    let tmp = home.join("notch.tmp");
    std::fs::write(&tmp, format!("{{\"port\":{},\"token\":\"test-token\",\"pid\":1}}", g.port)).unwrap();
    std::fs::rename(tmp, home.join("notch.json")).unwrap();
}

impl Notch {
    pub fn start(g: Option<&Gateway>) -> Notch {
        Notch::start_with(g, &[])
    }
    pub fn start_with(g: Option<&Gateway>, args: &[&str]) -> Notch {
        let home = home();
        if let Some(g) = g {
            tell(&home, g);
        }
        // In a folder of its own, where no app lies beside it: a test never opens a real window.
        let program = home.join(PathBuf::from(NOTCH).file_name().unwrap());
        std::fs::copy(NOTCH, &program).unwrap();
        let child = Command::new(program).args(args).env("CLAUDE_NONSTOP_HOME", &home).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
        let n = Notch { child, home };
        if let Some(g) = g {
            wait("the notch to connect", || g.watchers() > 0);
        }
        n
    }
    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Notch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Windows holds on to a program's file for a moment after it ended.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.home).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Whether something becomes true within a second.
pub fn soon(mut done: impl FnMut() -> bool) -> bool {
    let from = Instant::now();
    while from.elapsed() < Duration::from_secs(1) {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

pub fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed() < Duration::from_secs(8), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The design's example as the gateway would send it.
pub fn snapshot(state: &str, notch: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let h = 3_600_000;
    format!(
        r#"{{"v":1,"state":"{state}","line":"account:main","automatic":true,"next":"account:studio","checkedAt":{},"checking":false,"connection":{{"ok":true}},"sessions":[{{"id":"a","name":"api-server","state":"{state}","detail":"Editing router.js","at":{},"pid":null}},{{"id":"b","name":"website","state":"idle","detail":null,"at":{},"pid":null}}],"lines":[{{"id":"account:main","name":"Main account","status":"active","sessionLeft":81,"weekLeft":84,"sessionResetsAt":{},"weekResetsAt":{},"backAt":null,"problem":null,"key":false}},{{"id":"account:work","name":"Work","status":"out","sessionLeft":0,"weekLeft":0,"backAt":{},"key":false}},{{"id":"account:studio","name":"Studio","status":"ready","sessionLeft":100,"weekLeft":100,"key":false}},{{"id":"account:side","name":"Side projects","status":"signin","key":false}},{{"id":"key:x","name":"Backup key","status":"ready","sessionLeft":null,"weekLeft":null,"key":true}}],"settings":{{"notch":{{"on":true,"edge":"top","at":0.5,"size":"icons","numbers":false,"over":"stay","open":"hover","hiddenUntil":null{notch}}},"widget":{{"on":false}}}}}}"#,
        now - 120_000,
        now - 5000,
        now - 240_000,
        now + h * 5 / 4,
        now + 140 * h,
        now + 4 * h
    )
}

/// The same, with the widget on.
pub fn with_widget(state: &str, notch: &str, widget: &str) -> String {
    snapshot(state, notch).replace(r#""widget":{"on":false}"#, &format!(r#""widget":{{"on":true,"look":"duo","numbers":false,"popUp":true,"click":"panel","side":"right","tray":false{widget}}}"#))
}

/// The notch's window that feels the pointer.
#[cfg(windows)]
pub fn touch_window(pid: u32) -> windows::Win32::Foundation::HWND {
    window_of(pid, "claude-nonstop notch")
}
#[cfg(windows)]
pub fn window_of(pid: u32, class: &str) -> windows::Win32::Foundation::HWND {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId};
    struct Look<'a> {
        pid: u32,
        class: &'a str,
        found: HWND,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let mut pid = 0;
        let mut class = [0u16; 64];
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let n = GetClassNameW(h, &mut class);
            if pid == look.pid && String::from_utf16_lossy(&class[..n as usize]) == look.class {
                look.found = h;
            }
        }
        BOOL(1)
    }
    let mut look = Look { pid, class, found: HWND::default() };
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut look as *mut _ as isize)) };
    look.found
}
