//! The notch at the screen's edge, and the taskbar widget. It sleeps until the gateway, the
//! screen or the person has something to say (native/spec/notch.md).

#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(any(unix, test))]
// On Windows it's only here to be tested.
#[cfg_attr(windows, allow(dead_code))]
mod desk;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod options;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

/// One line in claude-nonstop's own log. Never anything from a session, only what went wrong here.
pub fn log(message: &str) {
    use std::io::Write;
    // Showing made-up data has nothing to do with this person's own folder.
    if std::env::args().any(|a| a == "--demo") {
        eprintln!("{message}");
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(gate::home().join("notch.log")) {
        let _ = writeln!(f, "{now} {message}");
    }
}

fn main() {
    let options = match options::Options::read(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(why) => {
            eprintln!("claude-nonstop-notch: {why}");
            std::process::exit(2);
        }
    };
    if options.version {
        return println!("claude-nonstop-notch {}", env!("CARGO_PKG_VERSION"));
    }
    #[cfg(windows)]
    let code = win::run(options);
    #[cfg(target_os = "macos")]
    let code = mac::run(options);
    #[cfg(target_os = "linux")]
    let code = linux::run(options);
    std::process::exit(code);
}
