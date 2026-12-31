//! The real window against a stand-in for the gateway: it asks for a link with the notch's token,
//! opens it, stays the only one, starts what's missing, and leaves nothing behind.
#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};

const APP: &str = env!("CARGO_BIN_EXE_claude-nonstop-app");

fn wait(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed() < Duration::from_secs(seconds), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Answers like the gateway, and writes down what it was asked, first line and all headers.
fn gateway() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || answer(s, port, &log));
        }
    });
    (port, asked)
}

fn answer(mut s: TcpStream, port: u16, log: &Mutex<Vec<String>>) {
    let mut b = vec![0u8; 16384];
    let n = s.read(&mut b).unwrap_or(0);
    let head = String::from_utf8_lossy(&b[..n]).into_owned();
    if head.is_empty() {
        return;
    }
    log.lock().unwrap().push(head.clone());
    let reply = if head.starts_with("POST /api/app-link") {
        let body = format!("{{\"url\":\"http://127.0.0.1:{port}/auth?l=once\"}}");
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    } else if head.starts_with("GET /auth?l=once") {
        "HTTP/1.1 302 Found\r\nLocation: /\r\nSet-Cookie: cn_ui=x; HttpOnly; SameSite=Strict; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
    } else {
        // The page says what it was told, and tries to leave.
        let body = "<script>fetch('/said?window='+window.__CN_WINDOW__+'&press='+typeof window.__CN_INVOKE__+'&tauri='+typeof window.__TAURI__);setTimeout(function(){location.href='http://127.0.0.1:9/away'},300);setTimeout(function(){fetch('/still-here')},900)</script>";
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    };
    let _ = s.write_all(reply.as_bytes());
}

fn home(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("claude-nonstop app test {} {name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn start(home: &Path) -> Child {
    Command::new(APP).env("CLAUDE_NONSTOP_HOME", home).spawn().unwrap()
}
fn window(pid: u32) -> Option<HWND> {
    let h = unsafe { FindWindowW(w!("claude-nonstop app"), PCWSTR::null()) }.ok()?;
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
    (owner == pid && unsafe { IsWindowVisible(h) }.as_bool()).then_some(h)
}
/// The web view's own processes for this folder.
fn helpers(home: &Path) -> usize {
    let name = home.file_name().unwrap().to_string_lossy().into_owned();
    let out = Command::new("powershell").args(["-NoProfile", "-Command", &format!("@(Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Where-Object {{ $_.CommandLine -like '*{name}*' }}).Count")]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(99)
}

#[test]
fn opens_the_gateways_page_and_leaves_nothing_behind() {
    let home = home("opens");
    let (port, asked) = gateway();
    std::fs::write(home.join("notch.json"), format!("{{\"port\":{port},\"token\":\"notch-token\",\"pid\":1}}")).unwrap();
    let mut app = start(&home);
    wait("the window", 10, || window(app.id()).is_some());
    let has = |what: &str| asked.lock().unwrap().iter().any(|a| a.starts_with(what));
    wait("its page", 20, || has("GET /said?"));
    let all = asked.lock().unwrap().clone();
    assert!(all[0].starts_with("POST /api/app-link HTTP/1.0\r\n") && all[0].contains("Authorization: Bearer notch-token\r\n"));
    let page = all.iter().find(|a| a.starts_with("GET / ")).expect("the page after the link");
    assert!(page.to_lowercase().contains("cookie: cn_ui=x"), "signed in by the link");
    assert!(all.iter().skip(1).all(|a| !a.contains("notch-token")), "the token goes nowhere else");
    let said = all.iter().find(|a| a.starts_with("GET /said?")).unwrap();
    assert!(said.contains("window=windows&press=function&tauri=undefined"), "{said}");
    wait("the page to still be there", 10, || has("GET /still-here"));
    // A second start brings the first one forward, and ends.
    let second = start(&home).wait().unwrap();
    assert!(second.success());
    assert!(app.try_wait().unwrap().is_none());
    assert!(helpers(&home) > 0);
    unsafe { PostMessageW(window(app.id()), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    wait("the program to end", 5, || app.try_wait().unwrap().is_some());
    wait("its helpers to end", 5, || helpers(&home) == 0);
    assert!(std::fs::read_to_string(home.join("app-window.json")).unwrap().contains("\"w\":"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn closes_when_claude_nonstop_is_removed_and_goes_into_the_start_menu() {
    let home = home("leaves");
    let (port, _asked) = gateway();
    std::fs::write(home.join("notch.json"), format!("{{\"port\":{port},\"token\":\"t\",\"pid\":1}}")).unwrap();
    let run = |args: &[&str]| Command::new(APP).args(args).env("CLAUDE_NONSTOP_HOME", &home).env("APPDATA", home.join("roaming é")).output().unwrap();
    assert!(run(&["--quit"]).status.success(), "nothing to close is fine");
    let mut app = start(&home);
    wait("the window", 10, || window(app.id()).is_some());
    assert!(run(&["--quit"]).status.success());
    wait("the program to end", 5, || app.try_wait().unwrap().is_some());
    let link = home.join("roaming é").join(r"Microsoft\Windows\Start Menu\Programs\claude-nonstop.lnk");
    assert!(run(&["--start-menu", "on"]).status.success() && link.exists());
    assert!(run(&["--start-menu", "off"]).status.success() && !link.exists());
    assert!(run(&["--start-menu", "off"]).status.success(), "gone already is fine");
    assert_eq!(String::from_utf8_lossy(&run(&["--version"]).stdout).trim(), format!("claude-nonstop-app {}", env!("CARGO_PKG_VERSION")));
    assert_eq!(run(&["--token", "x"]).status.code(), Some(2));
    wait("its helpers to end", 5, || helpers(&home) == 0);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn starts_the_gateway_when_nothing_answers() {
    let home = home("starts");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let (port, asked) = gateway();
    // What `claude-nonstop serve --background` does, as far as the app can see.
    std::fs::write(home.join("bin").join("claude-nonstop.cmd"), format!("@echo %* > \"%~dp0..\\ran.txt\"\r\n@echo {{\"port\":{port},\"token\":\"t\",\"pid\":1}}> \"%~dp0..\\notch.json\"\r\n")).unwrap();
    let mut app = start(&home);
    wait("the page of the gateway it started", 25, || asked.lock().unwrap().iter().any(|a| a.starts_with("GET /auth?l=once")));
    assert_eq!(std::fs::read_to_string(home.join("ran.txt")).unwrap().trim(), "serve --background");
    let _ = app.kill();
    let _ = app.wait();
    std::thread::sleep(Duration::from_millis(500));
    let _ = std::fs::remove_dir_all(&home);
}
