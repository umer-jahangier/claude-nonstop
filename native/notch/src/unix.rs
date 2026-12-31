//! Small questions to macOS and Linux: the time, a font for letters Archivo doesn't have, waiting
//! for the gateway's file, a session's window by its process, and one copy only.

use crate::desk::Event;
use notch_core::model::{Clock, Local};
use std::io::{Read, Write};
#[cfg(target_os = "macos")]
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    fn local(&self, ms: i64) -> Local {
        let secs = ms.div_euclid(1000) as _;
        let mut t: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&secs, &mut t) };
        Local { year: t.tm_year + 1900, month: t.tm_mon as u32 + 1, day: t.tm_mday as u32, weekday: t.tm_wday as u32, hour: t.tm_hour as u32, minute: t.tm_min as u32 }
    }
}

/// A font of the system that likely has this letter. Every one is looked at by its name only.
pub fn find_font(c: char) -> Option<(Vec<u8>, u32)> {
    let v = c as u32;
    let names: &[&str] = match v {
        0x0600..=0x07FF => &["geezapro", "notosansarabic", "dejavusans.ttf"],
        0x0590..=0x05FF => &["arialhb", "notosanshebrew", "dejavusans.ttf"],
        0x0900..=0x0DFF => &["kohinoor", "notosansdevanagari", "lohit-devanagari"],
        0x0E00..=0x0E7F => &["thonburi", "notosansthai"],
        0x1100..=0x11FF | 0xAC00..=0xD7AF => &["applesdgothicneo", "notosanscjk", "nanumgothic"],
        0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => &["pingfang", "hiragino sans", "notosanscjk", "droidsansfallback", "wqy"],
        _ => &["sfns.ttf", "helvetica", "notosans-regular", "dejavusans.ttf", "ubuntu[", "liberationsans-regular"],
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let roots: Vec<PathBuf> = if cfg!(target_os = "macos") { vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), home.join("Library/Fonts")] } else { vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")] };
    let mut files = Vec::new();
    let mut dirs: Vec<(PathBuf, u32)> = roots.into_iter().map(|d| (d, 0)).collect();
    while let Some((d, depth)) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() && depth < 4 {
                dirs.push((p, depth + 1));
            } else if matches!(p.extension().and_then(|x| x.to_str()), Some("ttf" | "ttc" | "otf")) {
                files.push(p);
            }
        }
    }
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    names.iter().find_map(|n| files.iter().find(|f| name(f).starts_with(n))).and_then(|f| std::fs::read(f).ok()).map(|d| (d, 0))
}

/// Blocks until the file is written again, or appears.
pub fn wait_for(file: &Path, seen: Option<SystemTime>) {
    let now = || std::fs::metadata(file).and_then(|m| m.modified()).ok();
    // Without its folder, the closest one that exists tells when it comes.
    let mut dir = file.parent().unwrap_or(Path::new("/"));
    while !dir.is_dir() {
        match dir.parent() {
            Some(p) => dir = p,
            None => break,
        }
    }
    let Some(watch) = Watch::on(dir) else {
        std::thread::sleep(Duration::from_secs(60));
        return;
    };
    // Watching starts first, so a change right after the look isn't missed.
    while now() == seen && watch.wait() {}
}

#[cfg(target_os = "linux")]
struct Watch(std::fs::File);
#[cfg(target_os = "linux")]
impl Watch {
    fn on(dir: &Path) -> Option<Watch> {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let f = unsafe { std::fs::File::from_raw_fd(fd) };
        (unsafe { libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_CREATE) } >= 0).then_some(Watch(f))
    }
    fn wait(&self) -> bool {
        (&self.0).read(&mut [0u8; 4096]).is_ok_and(|n| n > 0)
    }
}

#[cfg(target_os = "macos")]
struct Watch {
    dir: std::fs::File,
    queue: std::os::fd::OwnedFd,
}
#[cfg(target_os = "macos")]
impl Watch {
    fn on(dir: &Path) -> Option<Watch> {
        use std::os::fd::FromRawFd;
        let q = unsafe { libc::kqueue() };
        (q >= 0).then_some(())?;
        Some(Watch { dir: std::fs::File::open(dir).ok()?, queue: unsafe { std::os::fd::OwnedFd::from_raw_fd(q) } })
    }
    fn wait(&self) -> bool {
        let want = libc::kevent { ident: self.dir.as_raw_fd() as usize, filter: libc::EVFILT_VNODE, flags: libc::EV_ADD | libc::EV_ONESHOT, fflags: libc::NOTE_WRITE, data: 0, udata: std::ptr::null_mut() };
        let mut got = want;
        unsafe { libc::kevent(self.queue.as_raw_fd(), &want, 1, &mut got, 1, std::ptr::null()) > 0 }
    }
}

// ------------------------------------------------------------------ processes

/// A process, its parent, that one's parent, and so on.
pub fn family(pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    while let Some(p) = parent(*out.last().unwrap_or(&0)).filter(|p| *p > 1 && !out.contains(p)) {
        out.push(p);
        if out.len() > 12 {
            break;
        }
    }
    out
}
#[cfg(target_os = "linux")]
fn parent(pid: u32) -> Option<u32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in the middle may have spaces and brackets in it.
    s.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}
#[cfg(target_os = "macos")]
fn parent(pid: u32) -> Option<u32> {
    let mut i: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    (unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&mut i as *mut libc::proc_bsdinfo).cast(), size) } == size).then_some(i.pbi_ppid)
}

// ------------------------------------------------------------------ one copy only

fn door() -> PathBuf {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in gate::home().to_string_lossy().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("claude-nonstop-notch-{h:016x}"))
}

/// Tells the one that's running something: "q" to end, "o" to open its panel. False: there's none.
pub fn knock(what: &[u8]) -> bool {
    UnixStream::connect(door()).map(|mut s| s.write_all(what)).is_ok()
}

/// The door only this person's programs can knock on. None when another one runs. It waits a
/// moment first, because that one may be on its way out.
pub fn claim(patience: Duration) -> Option<UnixListener> {
    let from = Instant::now();
    let path = door();
    while knock(b"?") {
        if from.elapsed() > patience {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Left behind by one that ended badly.
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).ok()?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Some(l)
}

/// Listens at the door, on a thread that sleeps until somebody knocks.
pub fn listen(l: UnixListener, tell: impl Fn(Event) + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut what = [0u8; 1];
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = s.read(&mut what);
            match &what {
                b"q" => tell(Event::Quit),
                b"o" => tell(Event::Shortcut),
                _ => {}
            }
        }
    });
}
pub fn leave() {
    let _ = std::fs::remove_file(door());
}

/// Listens to the gateway, on a thread of its own.
pub fn follow(tell: impl Fn(Event) + Send + 'static) {
    use gate::News;
    let _ = std::thread::Builder::new().stack_size(192 * 1024).spawn(move || {
        gate::listen(
            |news| match news {
                News::Snapshot(text) => tell(Event::News(Some(text))),
                News::Gone => tell(Event::News(None)),
            },
            |seen| wait_for(&gate::file(), seen),
            Some(gate::door::Tools { key: || None, log: crate::log }),
        );
    });
}
