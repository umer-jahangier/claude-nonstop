//! One window only. The first program to start holds a door on this computer that only the same
//! person can knock on; a second one knocks, which brings the first forward, and ends.

use super::Do;
use tao::event_loop::EventLoopProxy;

/// Different for each claude-nonstop folder, so a copy that's being tried has a window of its own.
fn name() -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in gate::home().to_string_lossy().to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("claude-nonstop-app-{h:016x}")
}

/// Tells the window. When it's asked to close it usually does at once. But it can't hear anything
/// while the system's web view is still starting, which takes seconds the first time, and whoever
/// asks is waiting to delete this program.
fn pass_on(tell: &EventLoopProxy<Do>, what: Do) -> bool {
    let leave = matches!(what, Do::Leave);
    let heard = tell.send_event(what).is_ok();
    if leave {
        std::thread::sleep(std::time::Duration::from_secs(2));
        std::process::exit(0);
    }
    heard
}

pub struct Mine {
    #[cfg(windows)]
    knock: super::win::Knock,
    #[cfg(unix)]
    door: std::os::unix::net::UnixListener,
}

#[cfg(windows)]
pub fn claim() -> Option<Mine> {
    super::win::Knock::claim(&name()).map(|knock| Mine { knock })
}

/// Asks the window that's open to close.
#[cfg(windows)]
pub fn leave() {
    super::win::Knock::leave(&name());
}

#[cfg(windows)]
impl Mine {
    pub fn listen(self, tell: EventLoopProxy<Do>) {
        // It sleeps until somebody knocks.
        let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || {
            while let Some(what) = self.knock.wait() {
                if !pass_on(&tell, what) {
                    return;
                }
            }
        });
    }
}

/// A path of a socket may be a hundred letters long at most, so it doesn't lie in a deep folder.
#[cfg(unix)]
fn path() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from).join(name())
}

/// Knocks at the door. False when nobody's there.
#[cfg(unix)]
fn knock(what: &[u8]) -> bool {
    use std::io::Write;
    std::os::unix::net::UnixStream::connect(path()).map(|mut s| s.write_all(what)).is_ok()
}

#[cfg(unix)]
pub fn leave() {
    knock(b"q");
}

#[cfg(unix)]
pub fn claim() -> Option<Mine> {
    use std::os::unix::net::UnixListener;
    let _ = std::fs::create_dir_all(gate::home());
    let path = path();
    if knock(b"f") {
        return None;
    }
    // Left behind by one that ended badly.
    let _ = std::fs::remove_file(&path);
    let door = UnixListener::bind(&path).ok()?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Some(Mine { door })
}

#[cfg(unix)]
impl Mine {
    pub fn listen(self, tell: EventLoopProxy<Do>) {
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            use std::io::Read;
            for mut knock in self.door.incoming().flatten() {
                let mut what = [0u8; 1];
                let _ = knock.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                let _ = knock.read(&mut what);
                if !pass_on(&tell, if what == *b"q" { Do::Leave } else { Do::Front }) {
                    return;
                }
            }
        });
    }
}
