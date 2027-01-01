//! What's going on with the servers right now: which answer, which have an
//! open session, and the tunnels Wardlight holds open.
//!
//! * Sessions come from the process list, so `ssh prod-db` typed in any
//!   terminal counts.
//! * Reachability is one connection to the SSH port, at most every five
//!   minutes per server. Each one leaves a line in the server's log, and
//!   tools like fail2ban count them, so it isn't done more often. Servers
//!   behind a jump host can't be reached directly and aren't probed.
//! * A tunnel is an `ssh -N -L` child of ours; it ends with Wardlight.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;
use wardlight_vault::SshHost;

const PROBE_EVERY: Duration = Duration::from_secs(5 * 60);
const SCAN_EVERY: Duration = Duration::from_secs(3);
const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// Answered after this many milliseconds.
    Up(u32),
    Down,
}

/// What a server's lantern shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub reach: Option<Reach>,
    /// Seconds the longest open session has lasted.
    pub session: Option<u64>,
    /// Another server's session goes through this one.
    pub carrying: bool,
}

impl Status {
    pub fn is_live(&self) -> bool {
        self.session.is_some()
    }
}

#[derive(Default)]
struct Seen {
    reach: HashMap<Uuid, (Reach, Instant)>,
    probing: HashMap<Uuid, Instant>,
    found: Vec<Found>,
    scanning: bool,
    /// Bumped when something a person would notice changed.
    version: u64,
}

/// An `ssh` process.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    host: String,
    user: Option<String>,
    secs: u64,
    /// `ssh -W`: carries another connection.
    carries: bool,
    /// `ssh -N`: no session, only forwards.
    quiet: bool,
}

#[derive(Clone, Default)]
pub struct Live {
    /// `--demo`: made-up states by alias, and nothing is checked.
    pretend: Option<Arc<HashMap<String, Status>>>,
    seen: Arc<Mutex<Seen>>,
    last_scan: Option<Instant>,
    shown: u64,
}

impl Live {
    pub fn pretending(states: impl IntoIterator<Item = (&'static str, Status)>) -> Self {
        Self { pretend: Some(Arc::new(states.into_iter().map(|(a, s)| (a.to_owned(), s)).collect())), ..Self::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts whatever checks are due, off this thread. Returns true when
    /// there's something new to draw. Call about once a second while servers
    /// are on screen.
    pub fn tick(&mut self, hosts: &[SshHost], probe: bool) -> bool {
        if self.pretend.is_some() {
            return false;
        }
        if probe {
            self.probe_due(hosts);
        }
        if self.last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY) {
            self.last_scan = Some(Instant::now());
            self.scan();
        }
        let v = self.lock().version;
        let new = v != self.shown;
        self.shown = v;
        // An open session's minutes advance on their own.
        new || self.lock().found.iter().any(|f| f.secs % 60 < SCAN_EVERY.as_secs())
    }

    /// Asks again now, for "Try again".
    pub fn recheck(&self, h: &SshHost) {
        if self.pretend.is_some() {
            return;
        }
        self.lock().reach.remove(&h.id);
        self.lock().probing.remove(&h.id);
        self.probe_due(std::slice::from_ref(h));
    }

    pub fn is_checking(&self, id: Uuid) -> bool {
        self.lock().probing.contains_key(&id)
    }

    fn probe_due(&self, hosts: &[SshHost]) {
        for h in hosts.iter().filter(|h| h.jump_host.trim().is_empty()) {
            let mut s = self.lock();
            let fresh = s.reach.get(&h.id).is_some_and(|(_, at)| at.elapsed() < PROBE_EVERY);
            if fresh || s.probing.contains_key(&h.id) {
                continue;
            }
            s.probing.insert(h.id, Instant::now());
            drop(s);
            let (seen, id) = (self.seen.clone(), h.id);
            let host = if h.hostname.is_empty() { h.alias.clone() } else { h.hostname.clone() };
            let port = if h.port == 0 { 22 } else { h.port };
            std::thread::spawn(move || {
                let r = probe(&host, port);
                let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
                s.probing.remove(&id);
                s.reach.insert(id, (r, Instant::now()));
                s.version += 1;
            });
        }
    }

    fn scan(&self) {
        {
            let mut s = self.lock();
            if s.scanning {
                return;
            }
            s.scanning = true;
        }
        let seen = self.seen.clone();
        std::thread::spawn(move || {
            let found = processes();
            let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
            s.scanning = false;
            let same = s.found.len() == found.len() && s.found.iter().zip(&found).all(|(a, b)| a.host == b.host && a.user == b.user && a.quiet == b.quiet && a.carries == b.carries);
            s.found = found;
            if !same {
                s.version += 1;
            }
        });
    }

    pub fn status(&self, h: &SshHost) -> Status {
        if let Some(p) = &self.pretend {
            return p.get(&h.alias).copied().unwrap_or_default();
        }
        let s = self.lock();
        let mine = |f: &&Found| is_for(f, h);
        Status {
            reach: s.reach.get(&h.id).map(|(r, _)| *r),
            session: s.found.iter().filter(mine).filter(|f| !f.carries && !f.quiet).map(|f| f.secs).max(),
            carrying: s.found.iter().filter(mine).any(|f| f.carries),
        }
    }
}

fn is_for(f: &Found, h: &SshHost) -> bool {
    f.host == h.alias || (f.host.eq_ignore_ascii_case(&h.hostname) && f.user.as_ref().is_none_or(|u| *u == h.user))
}

/// Waits for the server's `SSH-2.0-…` greeting. Connecting alone proves
/// nothing: VPN and proxy apps answer for every address, even made-up ones.
fn probe(host: &str, port: u16) -> Reach {
    let Ok(addrs) = (host, port).to_socket_addrs() else { return Reach::Down };
    for a in addrs.take(3) {
        let t = Instant::now();
        let Ok(mut s) = TcpStream::connect_timeout(&a, TIMEOUT) else { continue };
        let connected = t.elapsed();
        let mut hello = [0u8; 4];
        if s.set_read_timeout(Some(TIMEOUT)).is_ok() && s.read_exact(&mut hello).is_ok() && &hello == b"SSH-" {
            // Each takes one round trip; through a proxy only the second does.
            let trip = connected.max(t.elapsed() - connected);
            return Reach::Up((trip.as_secs_f64() * 1000.0).round().max(1.0) as u32);
        }
    }
    Reach::Down
}

fn processes() -> Vec<Found> {
    if cfg!(windows) {
        return Vec::new();
    }
    let Ok(out) = Command::new("ps").args(["-axo", "etime=,command="]).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_process).collect()
}

fn parse_process(line: &str) -> Option<Found> {
    let mut words = line.split_whitespace();
    let secs = parse_etime(words.next()?)?;
    let program = words.next()?;
    if program.rsplit('/').next() != Some("ssh") {
        return None;
    }
    let (mut user, mut carries, mut quiet, mut host) = (None, false, false, None);
    while let Some(w) = words.next() {
        let Some(flags) = w.strip_prefix('-') else {
            host = Some(w);
            break;
        };
        // Bundled single letters; one that takes a value ends the bundle.
        for (i, c) in flags.char_indices() {
            carries |= c == 'W';
            quiet |= c == 'N';
            if "BbcDEeFIiJLlmOoPpQRSWw".contains(c) {
                let rest = &flags[i + c.len_utf8()..];
                let value = if rest.is_empty() { words.next() } else { Some(rest) };
                if c == 'l' {
                    user = value.map(str::to_owned);
                }
                break;
            }
        }
    }
    let host = host?;
    let host = host.strip_prefix("ssh://").unwrap_or(host);
    let (u, host) = match host.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_owned()), h),
        None => (None, host),
    };
    // A control master outlives its sessions and retitles itself.
    if host.is_empty() || line.contains("[mux]") {
        return None;
    }
    Some(Found { host: host.trim_end_matches('/').to_owned(), user: u.or(user), secs, carries, quiet })
}

/// `ps` elapsed time: `[[dd-]hh:]mm:ss`.
fn parse_etime(s: &str) -> Option<u64> {
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let mut total = 0;
    for p in rest.split(':') {
        total = total * 60 + p.parse::<u64>().ok()?;
    }
    rest.contains(':').then_some(days * 86400 + total)
}

/// `42 min`, `3 h 10 min`, `2 days`.
pub fn duration(secs: u64) -> String {
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min", secs / 60),
        3600..86400 => match secs / 60 % 60 {
            0 => format!("{} h", secs / 3600),
            m => format!("{} h {m} min", secs / 3600),
        },
        _ if secs < 2 * 86400 => "1 day".into(),
        _ => format!("{} days", secs / 86400),
    }
}

// -------------------------------------------------------------------- tunnels

struct Open {
    child: Child,
    err: Arc<Mutex<String>>,
}

/// The tunnels that are switched on. Clones share them; they close with the
/// last one.
#[derive(Clone, Default)]
pub struct Tunnels(Rc<RefCell<Held>>);

#[derive(Default)]
struct Held(HashMap<Uuid, Open>);

impl Held {
    fn close(&mut self, id: Uuid) {
        if let Some(mut o) = self.0.remove(&id) {
            let _ = o.child.kill();
            let _ = o.child.wait();
        }
    }
}

impl Tunnels {
    /// `ssh` (an argv ending in the host) with this forward and no session.
    pub fn open(&self, id: Uuid, mut ssh: Vec<String>, t: &wardlight_vault::Tunnel) -> Result<(), String> {
        let host = ssh.pop().ok_or("no host")?;
        // Say so plainly when the port is taken; ssh's own message is long.
        std::net::TcpListener::bind(("127.0.0.1", t.local_port)).map_err(|_| format!("Port {} is in use on this computer.", t.local_port))?;
        let remote = if t.remote_host.contains(':') { format!("[{}]", t.remote_host) } else { t.remote_host.clone() };
        let mut child = Command::new(&ssh[0])
            .args(&ssh[1..])
            .args(["-N", "-T", "-o", "ExitOnForwardFailure=yes", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3"])
            .args(["-L", &format!("127.0.0.1:{}:{remote}:{}", t.local_port, t.remote_port)])
            .arg(host)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let err = Arc::new(Mutex::new(String::new()));
        if let Some(mut pipe) = child.stderr.take() {
            let err = err.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut e = err.lock().unwrap_or_else(|e| e.into_inner());
                    e.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let cut = e.len().saturating_sub(4096);
                    if cut > 0 && e.is_char_boundary(cut) {
                        e.drain(..cut);
                    }
                }
            });
        }
        self.0.borrow_mut().0.insert(id, Open { child, err });
        Ok(())
    }

    pub fn close(&self, id: Uuid) {
        self.0.borrow_mut().close(id);
    }

    pub fn close_all(&self) {
        self.0.borrow_mut().close_all();
    }

    pub fn is_open(&self, id: Uuid) -> bool {
        self.0.borrow().0.contains_key(&id)
    }

    /// Tunnels that ended by themselves since the last call, with why.
    pub fn ended(&self) -> Vec<(Uuid, String)> {
        let mut held = self.0.borrow_mut();
        let done: Vec<Uuid> = held.0.iter_mut().filter_map(|(id, o)| matches!(o.child.try_wait(), Ok(Some(_)) | Err(_)).then_some(*id)).collect();
        done.into_iter()
            .filter_map(|id| {
                let o = held.0.remove(&id)?;
                let text = o.err.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let why = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("The connection closed.").to_owned();
                Some((id, why))
            })
            .collect()
    }
}

impl Held {
    fn close_all(&mut self) {
        for id in self.0.keys().copied().collect::<Vec<_>>() {
            self.close(id);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.close_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(line: &str) -> Option<Found> {
        parse_process(line)
    }

    #[test]
    fn reads_ssh_processes() {
        let f = found("   42:07 ssh prod-db").unwrap();
        assert_eq!((f.host.as_str(), f.secs, f.carries, f.quiet), ("prod-db", 42 * 60 + 7, false, false));
        let f = found("01:02:03 /usr/bin/ssh -p 2222 -o IdentityAgent=/x -vt sam@bastion.example uptime").unwrap();
        assert_eq!((f.host.as_str(), f.user.as_deref(), f.secs), ("bastion.example", Some("sam"), 3723));
        let f = found("2-00:00:10 ssh -W [10.0.0.5]:22 bastion").unwrap();
        assert!(f.carries && f.secs == 2 * 86400 + 10);
        assert!(found("00:05 ssh -NT -L 5433:localhost:5432 -l root db").unwrap().quiet);
        assert_eq!(found("00:05 ssh -lroot db").unwrap().user.as_deref(), Some("root"));
        assert_eq!(found("00:05 ssh ssh://sam@db/").unwrap().host, "db");
        for no in ["00:05 /usr/sbin/sshd -D", "00:05 ssh-agent -l", "00:05 vim ssh", "00:05 ssh", "garbage", "", "00:05 ssh: /tmp/x [mux]"] {
            assert_eq!(found(no), None, "{no}");
        }
    }

    #[test]
    fn matches_hosts() {
        let h = SshHost { alias: "db".into(), hostname: "10.0.0.5".into(), user: "postgres".into(), ..SshHost::default() };
        let f = |host: &str, user: Option<&str>| Found { host: host.into(), user: user.map(Into::into), secs: 1, carries: false, quiet: false };
        assert!(is_for(&f("db", None), &h));
        assert!(is_for(&f("10.0.0.5", Some("postgres")), &h));
        assert!(!is_for(&f("10.0.0.5", Some("root")), &h));
        assert!(!is_for(&f("other", None), &h));
    }

    #[test]
    fn says_how_long() {
        for (s, t) in [(5, "just now"), (60, "1 min"), (2520, "42 min"), (3600, "1 h"), (11400, "3 h 10 min"), (90000, "1 day"), (200000, "2 days")] {
            assert_eq!(duration(s), t);
        }
    }

    #[test]
    fn probes() {
        use std::io::Write;
        let serve = |hello: &'static [u8]| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || l.accept().unwrap().0.write_all(hello));
            port
        };
        assert!(matches!(probe("127.0.0.1", serve(b"SSH-2.0-OpenSSH_10.0\r\n")), Reach::Up(_)));
        // Something else answers, or a proxy accepts and hangs up.
        assert_eq!(probe("127.0.0.1", serve(b"HTTP/1.1 400\r\n")), Reach::Down);
        let port = serve(b"");
        assert_eq!(probe("127.0.0.1", port), Reach::Down);
        assert_eq!(probe("127.0.0.1", port), Reach::Down, "nothing listens any more");
    }

    #[test]
    fn a_tunnel_that_fails_says_why() {
        let t = |port| wardlight_vault::Tunnel { id: Uuid::new_v4(), name: "x".into(), local_port: port, remote_host: "localhost".into(), remote_port: 1 };
        let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = busy.local_addr().unwrap().port();
        let ts = Tunnels::default();
        let ssh = vec!["ssh".to_owned(), "-F".into(), "none".into(), "-p".into(), "1".into(), "127.0.0.1".into()];
        assert!(ts.open(Uuid::new_v4(), ssh.clone(), &t(port)).unwrap_err().contains("in use"));
        drop(busy);
        let id = Uuid::new_v4();
        ts.open(id, ssh, &t(port)).unwrap();
        assert!(ts.is_open(id));
        for _ in 0..100 {
            let e = ts.ended();
            if let Some((i, why)) = e.first() {
                assert_eq!(*i, id);
                assert!(why.contains("refused"), "{why}");
                assert!(!ts.is_open(id));
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("ssh never gave up");
    }
}
