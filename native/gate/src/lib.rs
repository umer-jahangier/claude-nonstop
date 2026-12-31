//! Talking to the gateway on this computer: one live stream that's blocked on, and a few small
//! requests when the person clicks something. Plain HTTP over a socket; nothing else is needed.
//!
//! The gateway writes its port and the notch's token to notch.json when it starts. When the
//! stream ends, the notch waits for that file to be written again, instead of trying over and over.

pub mod door;

use notch_core::json::Json;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[derive(Clone, PartialEq)]
pub struct Address {
    /// Where it's asked. Behind the door that's a port of the gateway's own.
    port: u16,
    /// The port everybody knows it by. The gateway answers to no other name.
    known: u16,
    token: String,
}

impl Address {
    /// The gateway's own page, without anything secret in it.
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.known)
    }
}

/// Starts the gateway with claude-nonstop's own command, when nothing answers.
pub fn start() -> io::Result<()> {
    let command = home().join("bin").join(if cfg!(windows) { "claude-nonstop.cmd" } else { "claude-nonstop" });
    // Where the installer put it on macOS and Linux, or wherever the terminal finds it.
    let user = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/claude-nonstop"));
    let command = if command.exists() { command } else { user.filter(|c| !cfg!(windows) && c.exists()).unwrap_or(command) };
    // Windows runs a .cmd through another program, which would be the only one to notice.
    if !command.exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} isn't there", command.display())));
    }
    let mut c = std::process::Command::new(command);
    c.args(["serve", "--background"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(NO_WINDOW);
    }
    // Reaped by its own thread: it goes to the background and ends at once.
    let mut child = c.spawn()?;
    std::thread::Builder::new().stack_size(64 * 1024).spawn(move || child.wait())?;
    Ok(())
}

/// The app's window, which lies beside this program. None when it isn't installed.
pub fn app() -> Option<PathBuf> {
    let name = if cfg!(windows) { "claude-nonstop-app.exe" } else if cfg!(target_os = "macos") { "claude-nonstop.app/Contents/MacOS/claude-nonstop-app" } else { "claude-nonstop-app" };
    std::env::current_exe().ok().map(|e| e.with_file_name(name)).filter(|a| a.exists())
}

/// Starts it on its own feet: it goes on when this program ends, and holds on to nothing of it.
pub fn open_app(app: PathBuf) -> io::Result<u32> {
    use std::process::Stdio;
    let mut child = std::process::Command::new(app).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let id = child.id();
    #[cfg(unix)]
    std::thread::Builder::new().stack_size(64 * 1024).spawn(move || child.wait())?;
    #[cfg(windows)]
    let _ = &mut child;
    Ok(id)
}

/// The folder claude-nonstop keeps its things in.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("CLAUDE_NONSTOP_HOME").filter(|h| !h.is_empty()) {
        return h.into();
    }
    let user = if cfg!(windows) { std::env::var_os("USERPROFILE") } else { std::env::var_os("HOME") };
    PathBuf::from(user.unwrap_or_default()).join(".claude-nonstop")
}

pub fn file() -> PathBuf {
    home().join("notch.json")
}

/// When the file was last written, to tell a new gateway from the one that just went away.
pub fn written() -> Option<SystemTime> {
    std::fs::metadata(file()).and_then(|m| m.modified()).ok()
}

pub fn address() -> Option<Address> {
    let j = Json::parse(&std::fs::read_to_string(file()).ok()?)?;
    let port = j.get("port").number().filter(|p| (1.0..65536.0).contains(p))? as u16;
    Some(Address { port, known: port, token: j.get("token").text()?.to_string() })
}

/// A connection that another thread can end while this one waits for it to say something.
struct Shared(Arc<TcpStream>);
impl Read for Shared {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(b)
    }
}

impl Address {
    // HTTP/1.0, so the answer comes as it is and not cut into chunks.
    fn ask(&self, method: &str, path: &str, body: &str) -> io::Result<BufReader<Shared>> {
        let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_secs(3))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        let all = format!("{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", self.known, self.token, body.len());
        s.write_all(all.as_bytes())?;
        Ok(BufReader::with_capacity(4096, Shared(Arc::new(s))))
    }

    /// One request: its status, and the body.
    pub fn request(&self, method: &str, path: &str, body: &str) -> io::Result<(u16, String)> {
        let mut r = self.ask(method, path, body)?;
        let status = head(&mut r)?;
        let mut text = String::new();
        r.take(4 * 1024 * 1024).read_to_string(&mut text)?;
        Ok((status, text))
    }

    /// Reads the live stream until it ends, and hands over each snapshot as it comes.
    pub fn follow(&self, each: impl FnMut(&str)) -> io::Result<()> {
        self.follow_from(|_| (), each)
    }
    /// The same, and `begun` gets the connection, to end it from another thread.
    fn follow_from(&self, begun: impl FnOnce(&Arc<TcpStream>), mut each: impl FnMut(&str)) -> io::Result<()> {
        let mut r = self.ask("GET", "/api/events?only=notch&ping=0", "")?;
        begun(&r.get_ref().0);
        let status = head(&mut r)?;
        if status != 200 {
            return Err(io::Error::other(format!("the gateway answered {status}")));
        }
        // From here on there's only waiting: for a change, or for the gateway to go away.
        r.get_ref().0.set_read_timeout(None)?;
        let mut line = String::new();
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if let Some(data) = line.strip_prefix("data: ") {
                each(data.trim_end());
                // A long line's room isn't kept until the next one.
                line = String::new();
            }
        }
    }
}

fn head(r: &mut impl BufRead) -> io::Result<u16> {
    let mut line = String::new();
    r.read_line(&mut line)?;
    let status = line.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| io::Error::other("not an HTTP answer"))?;
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 || line.trim().is_empty() {
            return Ok(status);
        }
    }
}

/// What the thread that listens has to say.
pub enum News {
    Snapshot(String),
    /// The gateway isn't there. The notch says so, and waits.
    Gone,
}

/// Listens for as long as the program runs. `wait` blocks until notch.json is written again
/// (each system has its own way to hear of that), given when it was last written. With door.json
/// there, it holds the gateway's addresses first, and wakes the gateway when it's needed.
pub fn listen(tell: impl Fn(News), wait: impl Fn(Option<SystemTime>), tools: Option<door::Tools>) {
    if let Some(d) = tools.and_then(door::Door::open) {
        d.listen(&tell);
    }
    loop {
        let seen = written();
        if let Some(a) = address() {
            let _ = a.follow(|text| tell(News::Snapshot(text.to_string())));
        }
        tell(News::Gone);
        // Written again meanwhile, by a gateway that just started: straight on.
        if written() == seen {
            wait(seen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn fake(answer: &'static str) -> (Address, mpsc::Receiver<String>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 2048];
            let n = s.read(&mut b).unwrap();
            tx.send(String::from_utf8_lossy(&b[..n]).into_owned()).unwrap();
            s.write_all(answer.as_bytes()).unwrap();
        });
        (Address { port, known: port, token: "t0ken".into() }, rx)
    }

    #[test]
    fn follows_the_stream_until_it_ends() {
        let (a, asked) = fake("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"a\":1}\n\n: ping\n\ndata: {\"a\":2}\n\n");
        let mut got = Vec::new();
        a.follow(|t| got.push(t.to_string())).unwrap();
        assert_eq!(got, ["{\"a\":1}", "{\"a\":2}"]);
        let asked = asked.recv().unwrap();
        assert!(asked.starts_with("GET /api/events?only=notch&ping=0 HTTP/1.0\r\n") && asked.contains("Authorization: Bearer t0ken\r\n"));
        assert!(!asked.lines().next().unwrap().contains("t0ken"), "the token is never part of an address");
    }

    #[test]
    fn a_refusal_or_no_answer_is_an_error() {
        let (a, _rx) = fake("HTTP/1.1 403 Forbidden\r\n\r\n{}");
        assert!(a.follow(|_| panic!("nothing to hand over")).is_err());
        assert!(Address { port: 1, known: 1, token: String::new() }.request("GET", "/", "").is_err());
    }

    #[test]
    fn sends_a_small_body() {
        let (a, asked) = fake("HTTP/1.0 200 OK\r\n\r\n{\"ok\":true}");
        assert_eq!(a.request("PUT", "/api/pin", "{\"id\":\"x\"}").unwrap(), (200, "{\"ok\":true}".into()));
        assert!(asked.recv().unwrap().ends_with("Content-Length: 10\r\n\r\n{\"id\":\"x\"}"));
    }
}
