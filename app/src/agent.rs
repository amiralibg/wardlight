//! The SSH agent's side of the app: which keys it offers, and asking the
//! person before one is used.
//!
//! Clients wait on their own threads (wardlight_ssh::agent). What needs a
//! person comes out as an [`Event`] for the shell, which shows the lock
//! screen or the approval window and answers.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use uuid::Uuid;
use wardlight_ssh::agent::{Ask, Gate, Offer, Peer, Purpose, public_blob};
use wardlight_ssh::known_hosts;
use wardlight_vault::{AgentRule, Hidden, Vault};

/// How long a client waits for the person. `sshd` gives up after 120 s.
pub const PATIENCE: Duration = Duration::from_secs(90);
/// Unlocking because an app asked also approves that app's next signature,
/// if it comes this soon after.
const GRACE: Duration = Duration::from_secs(20);

pub enum Event {
    /// An app needs a key and the vault is locked.
    Unlock { app: String },
    /// An app wants to use a key.
    Approve(Prompt),
}

/// What the approval window shows, and where its answer goes.
pub struct Prompt {
    pub title: String,
    pub detail: String,
    pub app: String,
    /// Offer "don't ask again until I lock".
    pub can_remember: bool,
    pub asked: Instant,
    /// The browser connection this is about, when it isn't a key.
    pub browser: Option<u64>,
    use_of: (String, Vec<u8>),
    reply: mpsc::Sender<Answer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Deny,
    Once,
    /// For this app and key until the vault locks.
    UntilLock,
}

impl Prompt {
    /// May this browser fill logins? Nobody waits on the channel: the shell
    /// reads the answer where it closes the window.
    pub fn for_browser(link: u64, name: &str) -> Self {
        Self {
            title: format!("Fill logins in {name}?"),
            detail: format!("You’ll only be asked once. {name} gets one login at a time, when you ask for it."),
            app: name.into(),
            can_remember: false,
            asked: Instant::now(),
            browser: Some(link),
            use_of: Default::default(),
            reply: mpsc::channel().0,
        }
    }

    pub fn answer(&self, a: Answer) {
        let _ = self.reply.send(a);
    }

    /// Fraction of the client's patience left, 1 → 0.
    pub fn left(&self) -> f32 {
        1.0 - (self.asked.elapsed().as_secs_f32() / PATIENCE.as_secs_f32()).min(1.0)
    }
}

struct Held {
    offer: Offer,
    private: Hidden,
    rule: AgentRule,
}

struct KnownHost {
    alias: String,
    hostname: String,
    port: u16,
}

#[derive(Default)]
struct State {
    open: bool,
    keys: Vec<Held>,
    /// Public keys, kept while locked so `ssh` still learns which keys exist.
    known: Vec<Offer>,
    hosts: Vec<KnownHost>,
    approved: HashSet<(String, Vec<u8>)>,
    /// Who the vault was unlocked for, and when.
    grace: Option<(String, Instant)>,
    /// Counts "not now" answers on the lock screen, to release who waits.
    refusals: u64,
    waiting: usize,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    events: UnboundedSender<Event>,
    known_hosts: PathBuf,
}

/// The running agent. Cheap to clone; the server stops with the last one.
#[derive(Clone)]
pub struct Agent {
    shared: Arc<Shared>,
    #[cfg(unix)]
    server: Arc<wardlight_ssh::agent::Server>,
}

impl Agent {
    /// Where the agent listens: `~/.ssh/wardlight.sock`.
    pub fn socket(ssh_dir: &Path) -> PathBuf {
        ssh_dir.join("wardlight.sock")
    }

    #[cfg(unix)]
    pub fn start(ssh_dir: &Path) -> Result<(Self, UnboundedReceiver<Event>), String> {
        let (tx, rx) = unbounded();
        let shared = Arc::new(Shared { state: Mutex::default(), changed: Condvar::new(), events: tx, known_hosts: ssh_dir.join("known_hosts") });
        let server = wardlight_ssh::agent::Server::start(&Self::socket(ssh_dir), shared.clone()).map_err(|e| e.to_string())?;
        Ok((Self { shared, server: Arc::new(server) }, rx))
    }

    #[cfg(not(unix))]
    pub fn start(_: &Path) -> Result<(Self, UnboundedReceiver<Event>), String> {
        Err("the SSH agent isn't available on Windows yet".into())
    }

    pub fn path(&self) -> &Path {
        #[cfg(unix)]
        return self.server.path();
        #[cfg(not(unix))]
        return Path::new("");
    }

    /// The vault opened or changed: serve its keys.
    pub fn sync(&self, vault: &Vault) {
        let mut s = self.shared.lock();
        s.keys = vault
            .ssh_keys
            .iter()
            .filter(|k| k.agent != AgentRule::Off)
            .filter_map(|k| {
                let blob = public_blob(&k.public_key).ok()?;
                Some(Held { offer: Offer { blob, name: k.name.clone() }, private: k.private_key.clone(), rule: k.agent })
            })
            .collect();
        s.known = s.keys.iter().map(|k| k.offer.clone()).collect();
        s.hosts = vault
            .ssh_hosts
            .iter()
            .map(|h| KnownHost { alias: h.alias.clone(), hostname: if h.hostname.is_empty() { h.alias.clone() } else { h.hostname.clone() }, port: h.port })
            .collect();
        s.open = true;
        drop(s);
        self.shared.changed.notify_all();
    }

    /// The vault locked: drop the private keys (they zeroize) and every
    /// approval.
    pub fn lock(&self) {
        let mut s = self.shared.lock();
        s.open = false;
        s.keys.clear();
        s.approved.clear();
        s.grace = None;
        s.hosts.clear();
    }

    /// "Not now" on the lock screen: the waiting clients get no signature.
    pub fn refuse_unlock(&self) {
        self.shared.lock().refusals += 1;
        self.shared.changed.notify_all();
    }

    /// Is a client still waiting for the vault to open?
    pub fn is_waiting(&self) -> bool {
        self.shared.lock().waiting > 0
    }

    /// Already answered by an approval given meanwhile (git opens several
    /// connections at once).
    pub fn already_allowed(&self, p: &Prompt) -> bool {
        self.shared.lock().approved.contains(&p.use_of)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the vault is open. False when the person refused or the
    /// time ran out.
    fn wait_open(&self, peer: &Peer) -> bool {
        let mut s = self.lock();
        if s.open {
            return true;
        }
        let refusals = s.refusals;
        s.waiting += 1;
        let _ = self.events.unbounded_send(Event::Unlock { app: peer.app.clone() });
        let until = Instant::now() + PATIENCE;
        while !s.open && s.refusals == refusals {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            s = self.changed.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        s.waiting -= 1;
        if s.open {
            s.grace = Some((peer.scope.clone(), Instant::now()));
        }
        s.open
    }
}

/// Our own `ssh` children (tunnels) are things the person just switched on.
fn is_ours(peer: &Peer) -> bool {
    peer.scope.ends_with(&format!("#{}", std::process::id()))
}

impl Gate for Shared {
    fn offers(&self, peer: &Peer) -> Vec<Offer> {
        {
            let s = self.lock();
            if s.open || !s.known.is_empty() {
                return s.known.clone();
            }
        }
        // Locked since we started, so we don't know any keys yet.
        if self.wait_open(peer) { self.lock().known.clone() } else { Vec::new() }
    }

    fn allow(&self, ask: &Ask) -> Option<Hidden> {
        if !self.wait_open(&ask.peer) {
            return None;
        }
        let use_of = (ask.peer.scope.clone(), ask.blob.clone());
        let (prompt, rx, rule) = {
            let mut s = self.lock();
            let key = s.keys.iter().find(|k| k.offer.blob == ask.blob)?;
            let rule = key.rule;
            // A remote machine asking through a forwarded agent always asks.
            let quiet = !ask.forwarded && ask.purpose != Purpose::Unknown && rule != AgentRule::Each;
            if quiet && (rule == AgentRule::Always || is_ours(&ask.peer) || s.approved.contains(&use_of)) {
                return Some(key.private.clone());
            }
            let name = key.offer.name.clone();
            if quiet && s.grace.take_if(|(scope, at)| *scope == ask.peer.scope && at.elapsed() < GRACE).is_some() {
                s.approved.insert(use_of);
                return s.keys.iter().find(|k| k.offer.blob == ask.blob).map(|k| k.private.clone());
            }
            let server = ask.host_key.as_ref().and_then(|k| self.server_name(&s.hosts, k));
            let (title, detail) = words(ask, &name, server.as_deref());
            let (tx, rx) = mpsc::channel();
            let prompt = Prompt { title, detail, app: ask.peer.app.clone(), can_remember: quiet, asked: Instant::now(), browser: None, use_of: use_of.clone(), reply: tx };
            (prompt, rx, rule)
        };
        self.events.unbounded_send(Event::Approve(prompt)).ok()?;
        let answer = rx.recv_timeout(PATIENCE).unwrap_or(Answer::Deny);
        if answer == Answer::Deny {
            return None;
        }
        // The vault may have locked while the window was up.
        let mut s = self.lock();
        let private = s.keys.iter().find(|k| k.offer.blob == ask.blob)?.private.clone();
        if answer == Answer::UntilLock && rule != AgentRule::Each {
            s.approved.insert(use_of);
        }
        Some(private)
    }
}

impl Shared {
    /// The server's alias in the vault, else its name in known_hosts.
    fn server_name(&self, hosts: &[KnownHost], key: &[u8]) -> Option<String> {
        let text = std::fs::read_to_string(&self.known_hosts).ok()?;
        hosts
            .iter()
            .find(|h| known_hosts::has(&text, key, &h.hostname, h.port))
            .map(|h| h.alias.clone())
            .or_else(|| known_hosts::any_name(&text, key))
    }
}

/// The question, in the person's terms.
fn words(ask: &Ask, key: &str, server: Option<&str>) -> (String, String) {
    let who = if ask.forwarded { format!("A server you reached from {}", ask.peer.app) } else { ask.peer.app.clone() };
    let uses = format!("{who} wants to use your key {key}");
    match (&ask.purpose, server) {
        (Purpose::SignIn { .. }, Some(s)) => (format!("Sign in to {s}?"), uses),
        (Purpose::SignIn { user }, None) => (format!("Sign in as {user}?"), format!("{uses} on a server Wardlight doesn't know")),
        (Purpose::Signature { namespace }, _) if namespace == "git" => ("Sign a commit or tag?".into(), uses),
        (Purpose::Signature { namespace }, _) => (format!("Sign something for “{namespace}”?"), uses),
        (Purpose::Unknown, _) => (format!("Use {key}?"), format!("{who} wants a signature, and Wardlight can't tell what it's for")),
    }
}

/// Where a linked key's public half goes, so `ssh` can pick it in the agent:
/// `~/.ssh/wardlight/<name>.pub`. Keys whose names come out the same get part
/// of their id added.
pub fn public_file(ssh_dir: &Path, vault: &Vault, key: Uuid) -> Option<PathBuf> {
    let k = vault.ssh_key(key)?;
    let slug = wardlight_ssh::keys::slug(&k.name);
    let clash = vault.ssh_keys.iter().take_while(|o| o.id != key).any(|o| wardlight_ssh::keys::slug(&o.name) == slug);
    let name = if clash { format!("{slug}-{}.pub", &key.simple().to_string()[..6]) } else { format!("{slug}.pub") };
    Some(ssh_dir.join("wardlight").join(name))
}

/// Writes the public keys that hosts are linked to. Nothing secret.
pub fn write_public_files(ssh_dir: &Path, vault: &Vault) -> std::io::Result<()> {
    let mut ids: Vec<Uuid> = vault.ssh_hosts.iter().filter_map(|h| h.key_id).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let (Some(path), Some(k)) = (public_file(ssh_dir, vault, id), vault.ssh_key(id)) else { continue };
        let text = format!("{}\n", k.public_key.trim());
        if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
            continue;
        }
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&path, text)?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use futures::StreamExt;
    use futures::executor::block_on;
    use wardlight_ssh::keys::{self, Kind};
    use wardlight_vault::SshHost;

    use super::*;

    fn vault(rule: AgentRule) -> Vault {
        let mut k = keys::to_vault(keys::generate(Kind::Ed25519, "c").unwrap(), "deploy");
        k.agent = rule;
        let h = SshHost { alias: "prod".into(), hostname: "prod.example".into(), key_id: Some(k.id), ..SshHost::default() };
        Vault { ssh_keys: vec![k], ssh_hosts: vec![h], ..Vault::default() }
    }

    fn ask(v: &Vault, scope: &str) -> Ask {
        Ask {
            blob: public_blob(&v.ssh_keys[0].public_key).unwrap(),
            peer: Peer { app: "Ghostty".into(), scope: scope.into() },
            purpose: Purpose::SignIn { user: "sam".into() },
            host_key: None,
            forwarded: false,
        }
    }

    fn start() -> (tempfile::TempDir, Agent, UnboundedReceiver<Event>) {
        let dir = tempfile::Builder::new().prefix("wl").tempdir_in("/tmp").unwrap();
        let (a, rx) = Agent::start(dir.path()).unwrap();
        (dir, a, rx)
    }

    /// Asks on a client thread; the closure is the person.
    fn using(a: &Agent, q: Ask) -> std::thread::JoinHandle<Option<Hidden>> {
        let shared = a.shared.clone();
        std::thread::spawn(move || shared.allow(&q))
    }

    fn prompt(rx: &mut UnboundedReceiver<Event>) -> Prompt {
        match block_on(rx.next()).unwrap() {
            Event::Approve(p) => p,
            Event::Unlock { .. } => panic!("asked to unlock"),
        }
    }

    #[test]
    fn asks_once_per_app_until_locked() {
        let (_d, a, mut rx) = start();
        let v = vault(AgentRule::Ask);
        a.sync(&v);
        let t = using(&a, ask(&v, "ghostty#1"));
        let p = prompt(&mut rx);
        assert!(p.can_remember);
        assert_eq!(p.detail, "Ghostty wants to use your key deploy on a server Wardlight doesn't know");
        p.answer(Answer::UntilLock);
        assert!(t.join().unwrap().is_some());
        // Same app: quiet. Another app: asked, and refused.
        assert!(using(&a, ask(&v, "ghostty#1")).join().unwrap().is_some());
        let t = using(&a, ask(&v, "other#2"));
        prompt(&mut rx).answer(Answer::Deny);
        assert!(t.join().unwrap().is_none());
        // Locking forgets the approval.
        a.lock();
        a.sync(&v);
        let t = using(&a, ask(&v, "ghostty#1"));
        prompt(&mut rx).answer(Answer::Once);
        assert!(t.join().unwrap().is_some());
        let t = using(&a, ask(&v, "ghostty#1"));
        prompt(&mut rx).answer(Answer::Deny);
        assert!(t.join().unwrap().is_none());
    }

    #[test]
    fn rules() {
        let (_d, a, mut rx) = start();
        let v = vault(AgentRule::Always);
        a.sync(&v);
        assert!(using(&a, ask(&v, "x#1")).join().unwrap().is_some());
        // Forwarded and unrecognized requests ask even then.
        let t = using(&a, Ask { forwarded: true, ..ask(&v, "x#1") });
        let p = prompt(&mut rx);
        assert!(!p.can_remember && p.detail.starts_with("A server you reached from Ghostty"));
        p.answer(Answer::Deny);
        assert!(t.join().unwrap().is_none());
        let t = using(&a, Ask { purpose: Purpose::Unknown, ..ask(&v, "x#1") });
        prompt(&mut rx).answer(Answer::Deny);
        assert!(t.join().unwrap().is_none());
        // Every time.
        let v = vault(AgentRule::Each);
        a.sync(&v);
        for _ in 0..2 {
            let t = using(&a, ask(&v, "x#1"));
            prompt(&mut rx).answer(Answer::UntilLock);
            assert!(t.join().unwrap().is_some());
        }
        // Never.
        let v = vault(AgentRule::Off);
        a.sync(&v);
        assert!(a.shared.offers(&Peer::default()).is_empty());
        assert!(using(&a, ask(&v, "x#1")).join().unwrap().is_none());
    }

    #[test]
    fn a_locked_vault_waits_for_the_person() {
        let (_d, a, mut rx) = start();
        let v = vault(AgentRule::Ask);
        let t = using(&a, ask(&v, "ghostty#1"));
        assert!(matches!(block_on(rx.next()).unwrap(), Event::Unlock { app } if app == "Ghostty"));
        assert!(a.is_waiting());
        // Unlocking for it is the approval.
        a.sync(&v);
        assert!(t.join().unwrap().is_some());
        assert!(!a.is_waiting());
        // "Not now".
        a.lock();
        let t = using(&a, ask(&v, "ghostty#1"));
        block_on(rx.next()).unwrap();
        a.refuse_unlock();
        assert!(t.join().unwrap().is_none());
        // Locked still lists the public keys, without asking.
        assert_eq!(a.shared.offers(&Peer::default()).len(), 1);
    }

    #[test]
    fn locking_while_asked_gives_nothing() {
        let (_d, a, mut rx) = start();
        let v = vault(AgentRule::Ask);
        a.sync(&v);
        let t = using(&a, ask(&v, "x#1"));
        let p = prompt(&mut rx);
        a.lock();
        p.answer(Answer::UntilLock);
        assert!(t.join().unwrap().is_none());
    }

    #[test]
    fn names_the_server_by_its_alias() {
        let (d, a, mut rx) = start();
        let v = vault(AgentRule::Ask);
        a.sync(&v);
        let host = keys::generate(Kind::Ed25519, "").unwrap();
        std::fs::write(d.path().join("known_hosts"), format!("prod.example {}\n", host.public_openssh)).unwrap();
        let t = using(&a, Ask { host_key: Some(public_blob(&host.public_openssh).unwrap()), ..ask(&v, "x#1") });
        let p = prompt(&mut rx);
        assert_eq!((p.title.as_str(), p.detail.as_str()), ("Sign in to prod?", "Ghostty wants to use your key deploy"));
        p.answer(Answer::Deny);
        t.join().unwrap();
    }

    #[test]
    fn public_files_dont_clash() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(AgentRule::Ask);
        let mut two = keys::to_vault(keys::generate(Kind::Ed25519, "c").unwrap(), "Deploy");
        two.agent = AgentRule::Ask;
        v.ssh_hosts.push(SshHost { alias: "b".into(), key_id: Some(two.id), ..SshHost::default() });
        v.ssh_keys.push(two);
        write_public_files(d.path(), &v).unwrap();
        for k in &v.ssh_keys {
            let p = public_file(d.path(), &v, k.id).unwrap();
            assert_eq!(std::fs::read_to_string(p).unwrap().trim(), k.public_key.trim());
        }
        assert_eq!(std::fs::read_dir(d.path().join("wardlight")).unwrap().count(), 2);
    }
}
