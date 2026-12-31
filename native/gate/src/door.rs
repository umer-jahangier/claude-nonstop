//! Holds the gateway's addresses while the gateway sleeps, and starts it when somebody comes or
//! when something is due (native/spec/sleeping-gateway.md). Bytes are passed on both ways as they
//! are: never read, never changed, never written down.
//!
//! The gateway is started as `serve --behind`. The two talk over its standard input and output,
//! one line each (src/rest.js says which). It sleeps only when this side agrees, because only this
//! side knows whether somebody is just coming in. If this program ends, the gateway's input ends,
//! and it takes the addresses itself.
//!
//! Every thread here is blocked while nothing happens: on a new connection, on bytes, or on a
//! change. The one timer is set for the moment something is due.

use super::{address, home, Address, News};
use notch_core::json::Json;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The exit code of a gateway that wants to be started again at once: it installed an update.
const AGAIN: i32 = 75;
/// How long a connection waits for the gateway to start.
const PATIENCE: Duration = Duration::from_secs(60);

/// What this program can do on this system, and the gate can't by itself.
#[derive(Clone, Copy)]
pub struct Tools {
    /// The vault's key, if this program can unlock it. Handed over through standard input only.
    pub key: fn() -> Option<String>,
    pub log: fn(&str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Asleep,
    Starting,
    /// The two ports it listens at, for plain connections and for encrypted ones (or 0).
    Awake { plain: u16, secure: u16 },
    /// It was told to sleep and is writing things down. Whoever comes now waits for the next one.
    Leaving,
}

struct Inner {
    state: State,
    /// Connections being passed on right now.
    open: usize,
    /// How many starts came to nothing.
    failed: u32,
    /// Counts the starts, to tell one gateway from the next.
    run: u32,
    to: Option<ChildStdin>,
    /// When it has to run again, in milliseconds since 1970.
    wake: Option<u64>,
    /// The addresses were given back.
    over: bool,
    /// The notch's own stream, straight to the gateway. Shared, not duplicated: on Windows a
    /// duplicate made right after connecting with a time limit believes it isn't connected, and
    /// can't end it.
    stream: Option<Arc<TcpStream>>,
}

pub struct Door {
    inner: Mutex<Inner>,
    changed: Condvar,
    run: Vec<String>,
    /// The addresses held, and whether they're the encrypted ones.
    held: Vec<Place>,
    tools: Tools,
}

static HERE: Mutex<Option<Arc<Door>>> = Mutex::new(None);

/// Whether this program holds the addresses. It mustn't end by itself then.
pub fn active() -> bool {
    HERE.lock().is_ok_and(|d| d.is_some())
}

/// Whether the gateway sleeps right now. What it wouldn't miss isn't worth waking it for.
pub fn asleep() -> bool {
    HERE.lock().is_ok_and(|d| d.as_ref().is_some_and(|d| d.lock().state == State::Asleep))
}

/// The computer woke up, or its clock changed: the timer may be late.
pub fn look() {
    if let Some(d) = HERE.lock().ok().and_then(|d| d.clone()) {
        d.changed.notify_all();
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// An address, and whether it's one for encrypted connections.
type Place = (SocketAddr, bool);

/// door.json: which addresses, and what to start.
fn plan(text: &str) -> Option<(Vec<Place>, Vec<String>)> {
    let j = Json::parse(text)?;
    let places: Vec<_> = j.get("addresses").list().iter().filter_map(|a| {
        let ip: IpAddr = a.get("host").text()?.parse().ok()?;
        let port = a.get("port").number().filter(|p| (1.0..65536.0).contains(p))? as u16;
        // Never an address other computers can reach.
        ip.is_loopback().then_some((SocketAddr::new(ip, port), a.get("secure").is()))
    }).collect();
    let run: Vec<String> = j.get("run").list().iter().filter_map(|r| r.text().map(str::to_string)).collect();
    (!places.is_empty() && run.len() > 1).then_some((places, run))
}

fn thread(size: usize, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().stack_size(size).spawn(work).map(|_| ())
}

impl Door {
    /// Takes the addresses. None when that isn't wanted, or when somebody else keeps them.
    pub fn open(tools: Tools) -> Option<Arc<Door>> {
        let (places, run) = plan(&std::fs::read_to_string(home().join("door.json")).ok()?)?;
        let from = Instant::now();
        let mut listeners = Vec::new();
        for (n, (at, secure)) in places.into_iter().enumerate() {
            // The gateway that ran until now lets go of them all at once, a moment after it
            // started this program. Without the first one there's no point in the others.
            let patience = if n == 0 { Duration::from_secs(10) } else { Duration::from_millis(500) };
            let tried = Instant::now();
            loop {
                match TcpListener::bind(at) {
                    Ok(l) => {
                        listeners.push((l, at, secure));
                        break;
                    }
                    Err(e) if tried.elapsed() < patience && e.kind() != io::ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(100)),
                    Err(e) if n == 0 => {
                        (tools.log)(&format!("can't hold {at} for the gateway: {e}"));
                        return None;
                    }
                    Err(_) => break,
                }
            }
        }
        let held = listeners.iter().map(|(_, at, secure)| (*at, *secure)).collect();
        let door = Arc::new(Door { inner: Mutex::new(Inner { state: State::Asleep, open: 0, failed: 0, run: 0, to: None, wake: wake_file(), over: false, stream: None }), changed: Condvar::new(), run, held, tools });
        for (l, _, secure) in listeners {
            let d = door.clone();
            thread(64 * 1024, move || d.accept(l, secure)).ok()?;
        }
        (tools.log)(&format!("holding {} addresses for the gateway, ready after {} ms", door.held.len(), from.elapsed().as_millis()));
        *HERE.lock().ok()? = Some(door.clone());
        Some(door)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ------------------------------------------------------------- passing connections on

    fn accept(self: Arc<Self>, l: TcpListener, secure: bool) {
        for client in l.incoming() {
            if self.lock().over {
                return;
            }
            match client {
                Ok(c) if c.peer_addr().is_ok_and(|a| a.ip().is_loopback()) => {
                    let d = self.clone();
                    let _ = thread(96 * 1024, move || d.pass(c, secure));
                }
                Ok(_) => {}
                // Out of something. It passes, but not in a tight loop.
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    fn pass(self: Arc<Self>, client: TcpStream, secure: bool) {
        for _ in 0..3 {
            let Some((run, port)) = self.enter(secure) else { return };
            let server = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
            if let Ok(server) = server {
                splice(client, server);
                self.lock().open -= 1;
                return;
            }
            // It ended this very moment. The next one takes the connection.
            let mut i = self.lock();
            i.open -= 1;
            let until = Instant::now() + Duration::from_secs(5);
            while i.run == run && matches!(i.state, State::Awake { .. }) && Instant::now() < until {
                i = self.changed.wait_timeout(i, Duration::from_secs(1)).map_or_else(|e| e.into_inner().0, |r| r.0);
            }
        }
    }

    /// Waits until the gateway is awake, starting it when it sleeps. From then on this connection
    /// counts, and it can't go to sleep.
    fn enter(self: &Arc<Self>, secure: bool) -> Option<(u32, u16)> {
        let mut i = self.lock();
        let failed = i.failed;
        let until = Instant::now() + PATIENCE;
        loop {
            match i.state {
                State::Awake { plain, secure: other } => {
                    let port = if secure { other } else { plain };
                    if port == 0 {
                        return None;
                    }
                    i.open += 1;
                    return Some((i.run, port));
                }
                State::Asleep if i.over || i.failed > failed + 1 => return None,
                State::Asleep => self.start(&mut i, "request"),
                State::Starting | State::Leaving => {}
            }
            let left = until.checked_duration_since(Instant::now())?;
            i = self.changed.wait_timeout(i, left).map_or_else(|e| e.into_inner().0, |r| r.0);
        }
    }

    // ------------------------------------------------------------- starting it

    /// Two at once start one gateway: whoever comes second finds it starting.
    fn start(self: &Arc<Self>, i: &mut Inner, why: &'static str) {
        i.state = State::Starting;
        i.run += 1;
        let d = self.clone();
        if thread(192 * 1024, move || d.live(why)).is_err() {
            i.state = State::Asleep;
            i.failed += 1;
        }
    }

    /// One life of the gateway, from its start to its end.
    fn live(self: Arc<Self>, why: &'static str) {
        let code = self.talk(why).unwrap_or_else(|e| {
            (self.tools.log)(&format!("couldn't start the gateway: {e}"));
            None
        });
        let mut i = self.lock();
        if i.state == State::Starting {
            i.failed += 1;
            (self.tools.log)(&format!("the gateway ended while it was starting (code {code:?})"));
        }
        i.state = State::Asleep;
        i.to = None;
        i.wake = wake_file();
        if code == Some(AGAIN) && !i.over {
            self.start(&mut i, "update");
        } else if i.open == 0 && !i.over {
            replace_myself(&self.tools);
        }
        drop(i);
        self.changed.notify_all();
    }

    fn talk(&self, why: &str) -> io::Result<Option<i32>> {
        let mut c = Command::new(&self.run[0]);
        c.args(&self.run[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // Node.js keeps its compiled code there, which makes every start but the first quicker.
        c.env("NODE_COMPILE_CACHE", home().join("cache"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(NO_WINDOW);
        }
        let mut child = c.spawn()?;
        let mut to = child.stdin.take().ok_or_else(|| io::Error::other("no input"))?;
        let ports: Vec<String> = self.held.iter().map(|(at, secure)| format!("[{},{}]", at.port(), u8::from(*secure))).collect();
        let key = (self.tools.key)().filter(|k| k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit()));
        let mut hello = format!("{{\"ports\":[{}],\"why\":\"{why}\"{}}}\n", ports.join(","), key.as_ref().map_or_else(String::new, |k| format!(",\"key\":\"{k}\""))).into_bytes();
        let sent = to.write_all(&hello).and_then(|()| to.flush());
        // Not kept any longer than it takes.
        hello.fill(0);
        if let Some(k) = key {
            k.into_bytes().fill(0);
        }
        let mut to = Some(to);
        if let Some(out) = child.stdout.take().filter(|_| sent.is_ok()) {
            for line in BufReader::with_capacity(512, out).lines() {
                let Ok(line) = line else { break };
                self.hear(line.trim(), &mut to);
            }
        }
        Ok(child.wait()?.code())
    }

    fn hear(&self, line: &str, first: &mut Option<ChildStdin>) {
        let mut i = self.lock();
        if let Some(ports) = line.strip_prefix("ready ") {
            let mut p = ports.split(' ').map(|p| p.parse().unwrap_or(0));
            i.state = State::Awake { plain: p.next().unwrap_or(0), secure: p.next().unwrap_or(0) };
            i.to = first.take();
        } else if line == "rest?" {
            // Decided here, under one lock with the connections: nobody is ever let in halfway.
            let rest = i.open == 0;
            if rest {
                i.state = State::Leaving;
            }
            if let Some(to) = &mut i.to {
                let _ = to.write_all(if rest { b"rest\n" } else { b"stay\n" });
            }
        } else if line == "let go" {
            i.over = true;
            drop(i);
            // Each listening thread wakes up once more, sees that it's over, and lets go.
            for (at, _) in &self.held {
                let _ = TcpStream::connect_timeout(at, Duration::from_secs(1));
            }
            if let Ok(mut h) = HERE.lock() {
                *h = None;
            }
            let mut i = self.lock();
            if let Some(to) = &mut i.to {
                let _ = to.write_all(b"yours\n");
            }
            // The notch asks at the public address from now on, like everybody else. What it
            // hears there also tells it whether there's still anything to show.
            if let Some(s) = i.stream.take() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
        self.changed.notify_all();
    }

    // ------------------------------------------------------------- the notch's own stream

    /// Listens for as long as the addresses are held, waking the gateway when something is due.
    /// While it sleeps, what it said last goes on being shown.
    pub fn listen(self: &Arc<Self>, tell: &impl Fn(News)) {
        let mut seen = 0;
        // Somebody just started this program: they want to see something.
        let mut i = self.lock();
        if i.state == State::Asleep {
            self.start(&mut i, "request");
        }
        drop(i);
        loop {
            let mut i = self.lock();
            let mut told = i.failed;
            let port = loop {
                if i.over {
                    return;
                }
                match i.state {
                    State::Awake { plain, .. } if i.run != seen => {
                        seen = i.run;
                        break plain;
                    }
                    State::Asleep => {
                        if i.failed > told {
                            told = i.failed;
                            tell(News::Gone);
                        }
                        if i.wake.is_some_and(|t| t <= now()) {
                            i.wake = None;
                            self.start(&mut i, "due");
                        }
                    }
                    _ => {}
                }
                i = match i.wake.filter(|_| i.state == State::Asleep) {
                    Some(t) => self.changed.wait_timeout(i, Duration::from_millis(t.saturating_sub(now()) + 50)).map_or_else(|e| e.into_inner().0, |r| r.0),
                    None => self.changed.wait(i).unwrap_or_else(|e| e.into_inner()),
                };
            };
            drop(i);
            if let Some(a) = address() {
                let keep = |s: &Arc<TcpStream>| {
                    let mut i = self.lock();
                    if i.over {
                        // Let go in this very moment.
                        let _ = s.shutdown(Shutdown::Both);
                    } else {
                        i.stream = Some(s.clone());
                    }
                };
                let _ = Address { port, ..a }.follow_from(keep, |text| tell(News::Snapshot(text.to_string())));
                self.lock().stream = None;
            }
        }
    }
}

fn wake_file() -> Option<u64> {
    let j = Json::parse(&std::fs::read_to_string(home().join("wake.json")).ok()?)?;
    j.get("at").number().filter(|t| *t > 0.0).map(|t| t as u64)
}

/// After an update the new program lies there already, but this one couldn't be replaced while it
/// passed connections on. Now it can.
fn replace_myself(tools: &Tools) {
    let dir = home().join("native");
    let Ok(version) = std::fs::read_to_string(dir.join("version")) else { return };
    if version.trim() == env!("CARGO_PKG_VERSION") || version.trim().is_empty() {
        return;
    }
    let next = dir.join(if cfg!(windows) { "claude-nonstop-notch.exe" } else { "claude-nonstop-notch" });
    if let Err(e) = Command::new(next).arg("--replace").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        (tools.log)(&format!("couldn't start the new version: {e}"));
    }
}

/// Passes bytes on both ways until both sides are done.
fn splice(client: TcpStream, server: TcpStream) {
    let (client, server) = (Arc::new(client), Arc::new(server));
    let (from_client, to_server) = (client.clone(), server.clone());
    let _ = (client.set_nodelay(true), server.set_nodelay(true));
    let (done, up) = std::sync::mpsc::channel::<()>();
    let started = thread(64 * 1024, move || {
        carry(&from_client, &to_server);
        drop(done);
    });
    if started.is_err() {
        return;
    }
    carry(&server, &client);
    // The gateway is done with it. The other side usually closes at once, too; if it doesn't, it
    // isn't waited for.
    let _ = up.recv_timeout(Duration::from_secs(2));
    let _ = client.shutdown(Shutdown::Both);
    let _ = server.shutdown(Shutdown::Both);
    let _ = up.recv();
}

fn carry(mut from: &TcpStream, mut to: &TcpStream) {
    let mut b = vec![0u8; 16 * 1024];
    loop {
        match from.read(&mut b) {
            Ok(0) => {
                // A side that says it's finished may still be listening.
                let _ = to.shutdown(Shutdown::Write);
                return;
            }
            Ok(n) if to.write_all(&b[..n]).is_ok() => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            // Cut off. The other side hears of it straight away, as it would without us.
            _ => {
                let _ = to.shutdown(Shutdown::Both);
                let _ = from.shutdown(Shutdown::Both);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_to_hold_and_never_an_open_address() {
        let (places, run) = plan(r#"{"addresses":[{"host":"127.0.0.1","port":43117,"secure":false},{"host":"::1","port":43117,"secure":false},{"host":"0.0.0.0","port":80,"secure":false},{"host":"127.0.0.1","port":443,"secure":true},{"host":"x","port":1}],"run":["C:\\node.exe","app.js","serve","--behind"]}"#).unwrap();
        assert_eq!(places, [("127.0.0.1:43117".parse().unwrap(), false), ("[::1]:43117".parse().unwrap(), false), ("127.0.0.1:443".parse().unwrap(), true)]);
        assert_eq!(run[0], "C:\\node.exe");
        assert!(plan("{}").is_none() && plan(r#"{"addresses":[{"host":"0.0.0.0","port":80}],"run":["a","b"]}"#).is_none());
    }

    /// The other half of the next test: a gateway of its own process, as small as it gets. It
    /// answers one line with the same line, says how it was started, and sleeps when told to.
    #[test]
    #[ignore = "started by the test below"]
    fn a_gateway() {
        let mut hello = String::new();
        io::stdin().read_line(&mut hello).unwrap();
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        println!("\nready {} 0", l.local_addr().unwrap().port());
        io::stdout().flush().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let hello = hello.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    match line.trim() {
                        // The notch's own stream: one snapshot, and then nothing for a long time.
                        l if l.starts_with("GET /api/events") => {
                            (&s).write_all(b"HTTP/1.1 200 OK\r\n\r\ndata: {}\n\n").unwrap();
                            let _ = r.read_to_string(&mut line);
                        }
                        "how" => (&s).write_all(hello.as_bytes()).unwrap(),
                        "tired" => {
                            drop((s, r));
                            std::thread::sleep(Duration::from_millis(100));
                            println!("rest?");
                        }
                        "update" => std::process::exit(AGAIN),
                        "off" => println!("let go"),
                        // Cut off partway, as when it dies.
                        "die" => {
                            (&s).write_all(b"half").unwrap();
                            std::process::exit(3);
                        }
                        _ => (&s).write_all(line.as_bytes()).unwrap(),
                    }
                });
            }
        });
        for line in io::stdin().lines() {
            match line.unwrap().as_str() {
                "rest" => {
                    std::fs::write(home().join("slept"), "").unwrap();
                    std::thread::sleep(Duration::from_millis(200));
                    std::process::exit(0);
                }
                "yours" => std::fs::write(home().join("yours"), "").unwrap(),
                _ => {}
            }
        }
        std::fs::write(home().join("alone"), "").unwrap();
    }

    fn ask(port: u16, what: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        s.write_all(format!("{what}\n").as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = s.read_to_string(&mut answer);
        answer
    }
    fn state(d: &Door) -> State {
        d.lock().state
    }
    fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let from = Instant::now();
        while !done() {
            assert!(from.elapsed() < Duration::from_secs(20), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // One test, because the folder and the held door belong to the whole program.
    #[test]
    fn starts_one_gateway_for_everybody_lets_it_sleep_and_gives_the_address_back() {
        let dir = std::env::temp_dir().join(format!("claude-nonstop door test {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CLAUDE_NONSTOP_HOME", &dir);
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let me = std::env::current_exe().unwrap().to_string_lossy().replace('\\', "\\\\");
        std::fs::write(dir.join("door.json"), format!(r#"{{"addresses":[{{"host":"127.0.0.1","port":{port},"secure":false}}],"run":["{me}","door::tests::a_gateway","--exact","--ignored","--nocapture"]}}"#)).unwrap();
        let tools = Tools { key: || Some("ab".repeat(32)), log: |m| eprintln!("{m}") };
        let d = Door::open(tools).unwrap();
        assert!(active());
        assert_eq!(state(&d), State::Asleep, "nothing runs until somebody comes");

        // Ten at once: all answered, by one gateway.
        let all: Vec<_> = (0..10).map(|n| std::thread::spawn(move || ask(port, &format!("hello {n}")))).collect();
        for (n, t) in all.into_iter().enumerate() {
            assert_eq!(t.join().unwrap(), format!("hello {n}\n"));
        }
        assert_eq!(d.lock().run, 1);
        assert_eq!(ask(port, "how").trim(), format!("{{\"ports\":[[{port},0]],\"why\":\"request\",\"key\":\"{}\"}}", "ab".repeat(32)));

        // It wants to sleep, but somebody is still connected.
        let mut held = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        wait("the connection to count", || d.lock().open == 1);
        ask(port, "tired");
        std::thread::sleep(Duration::from_millis(500));
        assert!(matches!(state(&d), State::Awake { .. }));
        held.write_all(b"still here\n").unwrap();
        let mut answer = String::new();
        held.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "still here\n");
        drop(held);
        wait("nobody to be connected", || d.lock().open == 0);

        // Now it sleeps. Whoever comes while it's leaving is answered by the next one.
        ask(port, "tired");
        wait("it to leave", || state(&d) == State::Leaving);
        assert_eq!(ask(port, "just in time"), "just in time\n");
        assert!(dir.join("slept").exists());
        assert_eq!(d.lock().run, 2);

        // An update starts it again by itself. A crash cuts the reply off, and the next one works.
        ask(port, "update");
        wait("the new version", || d.lock().run == 3 && matches!(state(&d), State::Awake { .. }));
        assert_eq!(ask(port, "die"), "half");
        assert_eq!(ask(port, "well again"), "well again\n");

        // Something is due.
        ask(port, "tired");
        wait("it to leave", || state(&d) != State::Awake { plain: 0, secure: 0 } && d.lock().open == 0 && state(&d) == State::Asleep);
        d.lock().wake = Some(now() + 300);
        let listening = d.clone();
        let runs = d.lock().run;
        std::fs::write(dir.join("notch.json"), format!(r#"{{"port":{port},"token":"t","pid":1}}"#)).unwrap();
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let end = ended.clone();
        std::thread::spawn(move || {
            listening.listen(&|_| {});
            end.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        wait("the timer", || d.lock().run > runs);
        ask(port, "tired");
        wait("it to sleep", || state(&d) == State::Asleep);
        d.lock().wake = Some(now() + 200);
        look();
        wait("the timer again", || matches!(state(&d), State::Awake { .. }));
        assert!(ask(port, "how").contains("\"why\":\"due\""));

        // The setting is switched off: the address is free, and the gateway is told so.
        wait("the notch's own stream", || d.lock().stream.is_some());
        ask(port, "off");
        wait("the stream to end", || ended.load(std::sync::atomic::Ordering::SeqCst));
        wait("the gateway to hear it", || dir.join("yours").exists());
        assert!(!active());
        wait("the address to be free", || TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
        // And without this program it knows that it's alone.
        d.lock().to = None;
        wait("the gateway to notice", || dir.join("alone").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
