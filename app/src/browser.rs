//! Filling logins in the browser: which connected browser may ask, what it
//! gets told, and which login goes where.
//!
//! Everything here runs on the UI thread, next to the vault. Connections
//! have their own threads (wardlight_browser::server) and only pass messages
//! on. What needs a person comes out as an [`Act`] for the shell.
//!
//! A secret leaves in exactly one place, [`Browsers::fill`], and only for a
//! browser the person allowed, for a page the login was saved for, after
//! they asked: a click on the lantern, Return in quick access, or Return on
//! the login in Wardlight.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use uuid::Uuid;
use wardlight_browser::setup::{self, Browser};
use wardlight_browser::site::{Fit, Page};
use wardlight_browser::wire::{Fields, Form, Said, Status, Tell};
use wardlight_vault::time::now_ms;
use wardlight_vault::totp::Totp;
use wardlight_vault::{AllowedBrowser, Entry, Hidden, Vault};

/// How long a click waits for the vault to open or the browser to be allowed.
const PATIENCE: Duration = Duration::from_secs(90);
/// How long signing in may take: from "open and fill" to the page, or from
/// the user name to the password on the next one.
const SIGNING_IN: Duration = Duration::from_secs(60);
/// A code asked for this soon after a password is for the same login.
const SAME_LOGIN: Duration = Duration::from_secs(5 * 60);

/// What the shell should do.
#[derive(Debug)]
pub enum Act {
    /// Ask whether this browser may fill logins.
    Allow { link: u64, browser: Browser },
    /// The person clicked the lantern and the vault is locked.
    Unlock { who: String, pid: i32 },
    /// Let them choose in quick access.
    Choose(Front),
    /// A login went out: the person is here.
    Filled,
    /// The page had no room for it after all.
    CopyInstead(Uuid),
}

/// How to reach a connected extension ([`wardlight_browser::server::Link`]).
pub trait Line {
    fn tell(&self, t: &Tell);
}

impl Line for wardlight_browser::server::Link {
    fn tell(&self, t: &Tell) {
        wardlight_browser::server::Link::tell(self, t);
    }
}

struct Conn {
    id: u64,
    browser: Browser,
    pid: i32,
    line: Box<dyn Line>,
    token: Hidden,
    version: String,
    /// It said who it is.
    greeted: bool,
    allowed: bool,
    /// "Not now": don't ask again until they click the lantern.
    refused: bool,
}

/// What a browser had in front when quick access was called for.
#[derive(Clone, Debug)]
pub struct Seen {
    link: u64,
    focused: bool,
    url: String,
    form: Option<Form>,
}

/// The site in front and its logins, best first.
#[derive(Clone, Debug)]
pub struct Front {
    link: u64,
    page: Page,
    form: Option<Form>,
    pub logins: Vec<Uuid>,
}

impl Front {
    pub fn site(&self) -> String {
        self.page.name()
    }

    /// What Return can do for a login of this site: nothing when the page
    /// has no field for it.
    pub fn fills(&self, e: &Entry) -> Option<&'static str> {
        let f = self.form.as_ref()?.fields;
        if !self.logins.contains(&e.id) || !has_any(e, f) {
            return None;
        }
        Some(if f.only_code() && !f.user { "Fill code" } else { "Fill" })
    }
}

struct Asked {
    id: u64,
    left: usize,
    best: Option<Seen>,
}

/// A login being signed in with, over more than one page.
struct Going {
    login: Uuid,
    /// The browser it began in; any for "open and fill".
    link: Option<u64>,
    until: Instant,
}

#[derive(Default)]
pub struct Browsers {
    pub server: Option<wardlight_browser::server::Server>,
    /// Why it isn't running.
    pub error: Option<String>,
    conns: Vec<Conn>,
    /// The click that waits for the vault or for permission.
    click: Option<(u64, Form, bool, Instant)>,
    asked: Option<Asked>,
    going: Option<Going>,
    /// The last login filled, for the page that asks for its code.
    last: Option<(String, Uuid, Instant)>,
    /// Fills on their way, by message id.
    sent: HashMap<u64, Uuid>,
    /// Told to restart for a newer extension, by browser process.
    reloaded: HashSet<i32>,
    n: u64,
}

fn proof(token: &Hidden) -> String {
    Sha256::digest(token.expose().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn code(e: &Entry) -> Option<Hidden> {
    (!e.totp.is_empty()).then(|| Totp::parse(e.totp.expose()).ok()).flatten().map(|t| t.now().0.into())
}

/// Does the login have something these fields ask for?
fn has_any(e: &Entry, f: Fields) -> bool {
    if f.pass {
        !e.password.is_empty()
    } else if f.code && !f.user {
        !e.totp.is_empty() && Totp::parse(e.totp.expose()).is_ok()
    } else {
        f.user && !e.username.is_empty()
    }
}

impl Browsers {
    fn next(&mut self) -> u64 {
        self.n += 1;
        self.n
    }

    fn conn(&self, id: u64) -> Option<&Conn> {
        self.conns.iter().find(|c| c.id == id)
    }

    /// Is this browser connected, and allowed? For Settings.
    pub fn state(&self, b: Browser) -> Option<bool> {
        let mut of = self.conns.iter().filter(|c| c.browser == b && c.greeted).peekable();
        of.peek()?;
        Some(of.any(|c| c.allowed))
    }

    /// A connected browser of this kind that hasn't been allowed.
    pub fn stranger(&self, browser: Browser) -> Option<Act> {
        self.conns.iter().find(|c| c.browser == browser && c.greeted && !c.allowed).map(|c| Act::Allow { link: c.id, browser })
    }

    /// Runs an older extension than the one Wardlight came with.
    pub fn is_old(&self, b: Browser) -> bool {
        self.conns.iter().any(|c| c.browser == b && c.greeted && c.version != setup::version())
    }

    pub fn joined(&mut self, id: u64, browser: Browser, pid: i32, line: Box<dyn Line>) {
        self.conns.push(Conn { id, browser, pid, line, token: Hidden::default(), version: String::new(), greeted: false, allowed: false, refused: false });
    }

    pub fn left(&mut self, id: u64) {
        self.conns.retain(|c| c.id != id);
        if self.click.as_ref().is_some_and(|c| c.0 == id) {
            self.click = None;
        }
    }

    /// Is a click still waiting for the vault to open?
    pub fn is_waiting(&self) -> bool {
        self.click.as_ref().is_some_and(|c| c.3.elapsed() < PATIENCE)
    }

    /// "Not now" on the lock screen.
    pub fn give_up(&mut self) {
        self.click = None;
    }

    // ------------------------------------------------------------- the vault

    /// The vault opened or changed.
    pub fn sync(&mut self, vault: &Vault) -> Vec<Act> {
        let mut acts = Vec::new();
        for c in &mut self.conns {
            if c.greeted {
                acts.extend(Self::greet(c, Some(vault)));
            }
        }
        acts.extend(self.resume(vault));
        acts
    }

    pub fn lock(&mut self) {
        self.click = None;
        self.going = None;
        self.last = None;
        self.sent.clear();
        for c in &mut self.conns {
            c.allowed = false;
            c.line.tell(&Tell::Status { status: Status::Locked });
        }
    }

    /// Tells an extension where it stands; an unknown one gets asked about.
    fn greet(c: &mut Conn, vault: Option<&Vault>) -> Option<Act> {
        c.allowed = vault.is_some_and(|v| !c.token.is_empty() && v.browsers.iter().any(|b| b.proof == proof(&c.token)));
        let status = match vault {
            None => Status::Locked,
            Some(_) if c.allowed => Status::Open,
            Some(_) => Status::Stranger,
        };
        c.line.tell(&Tell::Status { status });
        (status == Status::Stranger && !std::mem::replace(&mut c.refused, true)).then_some(Act::Allow { link: c.id, browser: c.browser })
    }

    /// The answer to [`Act::Allow`]. Returns what to keep in the vault.
    pub fn allow(&mut self, link: u64, yes: bool) -> Option<AllowedBrowser> {
        if !yes {
            self.click = self.click.take().filter(|c| c.0 != link);
            return None;
        }
        let c = self.conns.iter_mut().find(|c| c.id == link)?;
        // 244 random bits.
        c.token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()).into();
        c.line.tell(&Tell::Welcome { token: c.token.clone() });
        Some(AllowedBrowser { name: c.browser.name().into(), proof: proof(&c.token), added_at: now_ms() })
    }

    // ---------------------------------------------------- what browsers say

    pub fn said(&mut self, id: u64, said: Said, vault: Option<&Vault>) -> Vec<Act> {
        let Some(c) = self.conns.iter_mut().find(|c| c.id == id) else { return Vec::new() };
        match said {
            Said::Hello { token, version } => {
                (c.token, c.version, c.greeted) = (token, version, true);
                // Chrome and Ardia run it from a folder we just updated. Zen
                // keeps its own copy, so Settings says to install it again.
                if c.browser != Browser::Zen && c.version != setup::version() && self.reloaded.insert(c.pid) {
                    c.line.tell(&Tell::Reload);
                    return Vec::new();
                }
                Self::greet(c, vault).into_iter().collect()
            }
            Said::Look { id: q, form, active } => {
                let lit = c.allowed
                    && vault.is_some_and(|v| {
                        let page = Page::new(&form.url, &form.top);
                        page.is_some_and(|p| !self.fitting(v, &p, Some(form.fields)).is_empty())
                    });
                if let Some(c) = self.conn(id) {
                    c.line.tell(&Tell::Lit { id: q, lit });
                }
                match vault {
                    Some(v) if lit && active => self.go_on(id, &form, v),
                    _ => Vec::new(),
                }
            }
            Said::Want { form, sure } => {
                // Nothing to fill there, whatever the vault holds.
                let Some(page) = Page::new(&form.url, &form.top) else { return Vec::new() };
                let (browser, allowed, pid) = (c.browser, c.allowed, c.pid);
                self.click = Some((id, form, sure, Instant::now()));
                match vault {
                    None => vec![Act::Unlock { who: format!("{} is waiting to sign in to {}", browser.name(), page.name()), pid }],
                    Some(_) if !allowed => vec![Act::Allow { link: id, browser }],
                    Some(v) => self.resume(v),
                }
            }
            Said::Front { id: q, focused, url, form } => {
                if let Some(a) = self.asked.as_mut().filter(|a| a.id == q) {
                    a.left = a.left.saturating_sub(1);
                    if a.best.as_ref().is_none_or(|b| focused && !b.focused) {
                        a.best = Some(Seen { link: id, focused, url, form });
                    }
                }
                Vec::new()
            }
            Said::Filled { id: q, ok } => match self.sent.remove(&q) {
                Some(login) if !ok => {
                    self.going = None;
                    vec![Act::CopyInstead(login)]
                }
                _ => Vec::new(),
            },
        }
    }

    /// Carries out the click that waited, if it still can.
    fn resume(&mut self, vault: &Vault) -> Vec<Act> {
        let Some((link, form, sure, at)) = self.click.take() else { return Vec::new() };
        if at.elapsed() > PATIENCE {
            return Vec::new();
        }
        if !self.conn(link).is_some_and(|c| c.allowed) {
            // Not allowed yet: the question is up.
            self.click = Some((link, form, sure, at));
            return Vec::new();
        }
        let Some(page) = Page::new(&form.url, &form.top) else { return Vec::new() };
        let fit = self.fitting(vault, &page, Some(form.fields));
        match self.the_one(&page, form.fields, &fit).filter(|_| sure) {
            Some(login) => self.fill(link, &page, &form, login, vault),
            None => vec![Act::Choose(Front { link, page, form: Some(form), logins: fit.into_iter().map(|(_, id)| id).collect() })],
        }
    }

    // ------------------------------------------------------- the site in front

    /// Asks the browser with this process id what it has in front (`None`:
    /// any browser, for the demo). False when there's nobody to ask.
    pub fn ask_front(&mut self, pid: Option<i32>) -> bool {
        let id = self.next();
        let mut left = 0;
        // While locked nobody is known to be allowed; a token is enough to
        // ask, and nothing goes out before the vault has opened.
        for c in self.conns.iter().filter(|c| pid.is_none_or(|p| p == c.pid) && !c.token.is_empty()) {
            c.line.tell(&Tell::Front { id });
            left += 1;
        }
        self.asked = (left > 0).then_some(Asked { id, left, best: None });
        left > 0
    }

    /// Everyone asked has answered.
    pub fn front_ready(&self) -> bool {
        self.asked.as_ref().is_none_or(|a| a.left == 0)
    }

    pub fn take_seen(&mut self) -> Option<Seen> {
        self.asked.take()?.best
    }

    /// The site in front and its logins, if there are any.
    pub fn front(&self, seen: Seen, vault: &Vault) -> Option<Front> {
        if !self.conn(seen.link)?.allowed {
            return None;
        }
        // Without fields it's just the page, and Return copies.
        let form = seen.form.filter(|f| f.fields.any() && Page::new(&f.url, &f.top).is_some());
        let page = match &form {
            Some(f) => Page::new(&f.url, &f.top)?,
            None => Page::new(&seen.url, &seen.url)?,
        };
        let fields = form.as_ref().map(|f| f.fields);
        let mut logins = self.fitting(vault, &page, fields);
        if logins.is_empty() {
            logins = self.fitting(vault, &page, None);
        }
        (!logins.is_empty()).then(|| Front { link: seen.link, page, form, logins: logins.into_iter().map(|(_, id)| id).collect() })
    }

    /// Return in quick access.
    pub fn fill_front(&mut self, f: &Front, login: Uuid, vault: &Vault) -> Vec<Act> {
        match &f.form {
            Some(form) => self.fill(f.link, &f.page, form, login, vault),
            None => Vec::new(),
        }
    }

    // --------------------------------------------------------- open and fill

    pub fn any_allowed(&self) -> bool {
        self.conns.iter().any(|c| c.allowed)
    }

    /// Can the browser with this bundle id be filled right now?
    pub fn can_open_in(&self, bundle: &str) -> bool {
        self.conns.iter().any(|c| c.allowed && c.browser.signer().0 == bundle)
    }

    /// The person chose to sign in from Wardlight: the login's page is about
    /// to open, and gets filled when it asks.
    pub fn expect(&mut self, login: Uuid) {
        self.going = Some(Going { login, link: None, until: Instant::now() + SIGNING_IN });
    }

    /// The next page of a sign-in the person already asked for.
    fn go_on(&mut self, link: u64, form: &Form, vault: &Vault) -> Vec<Act> {
        let Some(g) = self.going.as_ref().filter(|g| g.until > Instant::now()) else { return Vec::new() };
        let first = g.link.is_none();
        if !first && (g.link != Some(link) || !form.fields.pass) || first && form.fields.only_code() {
            return Vec::new();
        }
        let login = g.login;
        let Some(page) = Page::new(&form.url, &form.top) else { return Vec::new() };
        if !self.fitting(vault, &page, Some(form.fields)).iter().any(|(_, id)| *id == login) {
            return Vec::new();
        }
        self.fill(link, &page, form, login, vault)
    }

    // --------------------------------------------------------------- choosing

    /// The logins saved for a page that have something for its fields.
    fn fitting(&self, vault: &Vault, page: &Page, fields: Option<Fields>) -> Vec<(Fit, Uuid)> {
        let recent = self.recent(page);
        let mut found: Vec<(Fit, &Entry)> = vault
            .entries
            .iter()
            .filter(|e| fields.is_none_or(|f| has_any(e, f)))
            .filter_map(|e| Some((page.fits(&e.url)?, e)))
            .collect();
        found.sort_by_key(|(fit, e)| (*fit, Some(e.id) != recent, !e.favorite, Reverse(e.updated_at)));
        found.into_iter().map(|(fit, e)| (fit, e.id)).collect()
    }

    fn recent(&self, page: &Page) -> Option<Uuid> {
        self.last.as_ref().filter(|(site, _, at)| *site == page.site() && at.elapsed() < SAME_LOGIN).map(|l| l.1)
    }

    /// The login a click means: the only one for this host, or the one whose
    /// password went in a moment ago when it's a code they need.
    fn the_one(&self, page: &Page, fields: Fields, fit: &[(Fit, Uuid)]) -> Option<Uuid> {
        if fields.only_code()
            && let Some(r) = self.recent(page).filter(|r| fit.iter().any(|(_, id)| id == r))
        {
            return Some(r);
        }
        match fit {
            [(_, only)] => Some(*only),
            [(a, first), (b, _), ..] if a < b => Some(*first),
            _ => None,
        }
    }

    /// Hands over one login. Everything above leads here or nowhere.
    fn fill(&mut self, link: u64, page: &Page, form: &Form, login: Uuid, vault: &Vault) -> Vec<Act> {
        let Some(e) = vault.entry(login) else { return Vec::new() };
        // Checked again, whoever called.
        if page.fits(&e.url).is_none() || !self.conn(link).is_some_and(|c| c.allowed) {
            return Vec::new();
        }
        let f = form.fields;
        let user = (f.user && !e.username.is_empty()).then(|| e.username.clone());
        let pass = (f.pass && !e.password.is_empty()).then(|| e.password.clone());
        let code = if f.code { code(e) } else { None };
        if user.is_none() && pass.is_none() && code.is_none() {
            return Vec::new();
        }
        let only_user = pass.is_none() && code.is_none();
        let id = self.next();
        self.sent.insert(id, login);
        self.last = Some((page.site(), login, Instant::now()));
        self.going = (only_user && !e.password.is_empty()).then(|| Going { login, link: Some(link), until: Instant::now() + SIGNING_IN });
        if let Some(c) = self.conn(link) {
            c.line.tell(&Tell::Fill { id, at: form.at.clone(), origin: page.origin(), user, pass, code });
        }
        vec![Act::Filled]
    }

    /// The browsers that are connected, by process.
    pub fn pids(&self) -> Vec<i32> {
        self.conns.iter().map(|c| c.pid).collect()
    }

    /// The browser a fill went to, to bring it back in front.
    pub fn pid(&self, f: &Front) -> Option<i32> {
        self.conn(f.link).map(|c| c.pid)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[derive(Clone, Default)]
    struct Wire(Rc<RefCell<Vec<serde_json::Value>>>);

    impl Line for Wire {
        fn tell(&self, t: &Tell) {
            self.0.borrow_mut().push(serde_json::from_slice(&t.to_bytes()).unwrap());
        }
    }

    impl Wire {
        fn all(&self) -> Vec<serde_json::Value> {
            std::mem::take(&mut self.0.borrow_mut())
        }
        fn fills(&self) -> Vec<serde_json::Value> {
            self.all().into_iter().filter(|m| m["tell"] == "fill").collect()
        }
    }

    fn login(title: &str, user: &str, url: &str, totp: bool) -> Entry {
        let mut e = Entry::new(title);
        (e.username, e.url, e.password) = (user.into(), url.into(), format!("pw-{title}").into());
        if totp {
            e.totp = "JBSWY3DPEHPK3PXP".into();
        }
        e
    }

    const ALL: Fields = Fields { user: true, pass: true, code: false };
    const USER: Fields = Fields { user: true, pass: false, code: false };
    const PASS: Fields = Fields { user: false, pass: true, code: false };
    const CODE: Fields = Fields { user: false, pass: false, code: true };

    fn form(url: &str, fields: Fields) -> Form {
        Form { url: url.into(), top: url.into(), fields, at: serde_json::json!({"tab": 5}) }
    }

    fn hello(token: &str) -> Said {
        Said::Hello { token: token.into(), version: setup::version().into() }
    }

    fn want(url: &str, fields: Fields) -> Said {
        Said::Want { form: form(url, fields), sure: true }
    }

    /// A browser the vault allows, and its vault.
    fn allowed(entries: Vec<Entry>) -> (Browsers, Wire, Vault) {
        let (mut b, w) = (Browsers::default(), Wire::default());
        let mut v = Vault { entries, ..Vault::default() };
        b.joined(1, Browser::Ardia, 100, Box::new(w.clone()));
        assert!(matches!(b.said(1, hello(""), Some(&v))[..], [Act::Allow { link: 1, .. }]));
        v.browsers.push(b.allow(1, true).unwrap());
        assert!(b.sync(&v).is_empty());
        w.all();
        (b, w, v)
    }

    #[test]
    fn a_new_browser_has_to_be_allowed_once() {
        let (mut b, w) = (Browsers::default(), Wire::default());
        let mut v = Vault { entries: vec![login("GitHub", "octo", "https://github.com", false)], ..Vault::default() };
        b.joined(1, Browser::Ardia, 100, Box::new(w.clone()));
        b.said(1, hello(""), Some(&v));
        assert_eq!(w.all()[0]["status"], "stranger");
        // It learns nothing until then, not even that there's a login.
        b.said(1, Said::Look { id: 7, form: form("https://github.com/login", ALL), active: true }, Some(&v));
        assert_eq!(w.all()[0]["lit"], false);
        // Clicking asks again, and allowing it carries on with the click.
        assert!(matches!(b.said(1, want("https://github.com/login", ALL), Some(&v))[..], [Act::Allow { .. }]));
        assert!(w.all().is_empty());
        v.browsers.push(b.allow(1, true).unwrap());
        let token = w.all()[0]["token"].as_str().unwrap().to_owned();
        assert!(!v.browsers[0].proof.contains(&token) && token.len() == 64);
        assert!(matches!(b.sync(&v)[..], [Act::Filled]));
        assert_eq!(w.fills()[0]["pass"], "pw-GitHub");
        // Back tomorrow, with its token.
        b.left(1);
        b.joined(2, Browser::Ardia, 101, Box::new(w.clone()));
        assert!(b.said(2, hello(&token), Some(&v)).is_empty());
        assert_eq!(w.all()[0]["status"], "open");
        // Somebody else's token, or a browser since removed.
        b.joined(3, Browser::Zen, 102, Box::new(w.clone()));
        assert!(matches!(b.said(3, hello("made-up"), Some(&v))[..], [Act::Allow { link: 3, .. }]));
        v.browsers.clear();
        b.sync(&v);
        w.all();
        b.said(2, want("https://github.com/login", ALL), Some(&v));
        assert!(w.fills().is_empty());
    }

    #[test]
    fn saying_no_ends_it() {
        let (mut b, w) = (Browsers::default(), Wire::default());
        let v = Vault { entries: vec![login("GitHub", "octo", "https://github.com", false)], ..Vault::default() };
        b.joined(1, Browser::Chrome, 100, Box::new(w.clone()));
        b.said(1, hello(""), Some(&v));
        b.said(1, want("https://github.com/login", ALL), Some(&v));
        assert!(b.allow(1, false).is_none());
        assert!(b.sync(&v).is_empty(), "and it isn't asked about at every change");
        assert!(w.fills().is_empty());
    }

    #[test]
    fn one_click_fills_the_only_login() {
        let (mut b, w, v) = allowed(vec![login("GitHub", "octo", "https://github.com", true), login("Linear", "sam", "https://linear.app", false)]);
        b.said(1, Said::Look { id: 7, form: form("https://github.com/login", ALL), active: true }, Some(&v));
        b.said(1, Said::Look { id: 8, form: form("https://gitlab.com/login", ALL), active: true }, Some(&v));
        let m = w.all();
        assert_eq!((m[0]["lit"].as_bool(), m[1]["lit"].as_bool()), (Some(true), Some(false)));
        assert!(matches!(b.said(1, want("https://github.com/login", ALL), Some(&v))[..], [Act::Filled]));
        let m = &w.fills()[0];
        assert_eq!((m["user"].as_str(), m["pass"].as_str(), m["origin"].as_str()), (Some("octo"), Some("pw-GitHub"), Some("https://github.com")));
        assert_eq!(m["at"]["tab"], 5);
        assert!(m.get("code").is_none(), "nothing the page has no field for");
    }

    #[test]
    fn a_click_that_might_be_a_trick_asks_first() {
        let (mut b, w, v) = allowed(vec![login("GitHub", "octo", "https://github.com", false)]);
        let acts = b.said(1, Said::Want { form: form("https://github.com/login", ALL), sure: false }, Some(&v));
        let [Act::Choose(f)] = &acts[..] else { panic!("{acts:?}") };
        assert_eq!((f.site().as_str(), f.logins.len()), ("github.com", 1));
        assert!(w.fills().is_empty());
    }

    #[test]
    fn several_logins_are_for_the_person_to_choose() {
        let (mut b, w, v) = allowed(vec![
            login("GitHub", "octo", "https://github.com", false),
            login("GitHub work", "octo-work", "https://github.com", false),
            login("Gist", "gist", "https://gist.github.com", false),
        ]);
        let acts = b.said(1, want("https://github.com/login", ALL), Some(&v));
        let [Act::Choose(f)] = &acts[..] else { panic!("{acts:?}") };
        assert_eq!(f.logins.len(), 3);
        assert_eq!(f.logins[2], v.entries[2].id, "another host of the site comes last");
        assert_eq!(f.fills(&v.entries[1]), Some("Fill"));
        assert!(w.fills().is_empty());
        let f = f.clone();
        b.fill_front(&f, v.entries[1].id, &v);
        assert_eq!(w.fills()[0]["user"], "octo-work");
        // The exact host's own login is the one a click means.
        b.said(1, want("https://gist.github.com/", ALL), Some(&v));
        assert_eq!(w.fills()[0]["user"], "gist");
    }

    #[test]
    fn never_on_another_site() {
        let (mut b, w, v) = allowed(vec![login("GitHub", "octo", "https://github.com", true)]);
        for url in ["https://github.com.evil.example/login", "http://github.com/login", "https://octo.github.io/", "file:///tmp/github.com"] {
            let acts = b.said(1, want(url, ALL), Some(&v));
            assert!(!acts.iter().any(|a| matches!(a, Act::Filled)), "{url}");
            b.said(1, Said::Look { id: 1, form: form(url, ALL), active: true }, Some(&v));
            assert!(w.all().iter().all(|m| m["tell"] == "lit" && m["lit"] == false), "{url}");
        }
        // GitHub's form in a frame on somebody else's page.
        let framed = Form { top: "https://evil.example/".into(), ..form("https://github.com/login", ALL) };
        assert!(b.said(1, Said::Want { form: framed, sure: true }, Some(&v)).is_empty());
        // Even if quick access were handed the wrong login for the site.
        let f = Front { link: 1, page: Page::new("https://linear.app/", "https://linear.app/").unwrap(), form: Some(form("https://linear.app/", ALL)), logins: vec![v.entries[0].id] };
        assert!(b.fill_front(&f, v.entries[0].id, &v).is_empty());
        assert!(w.fills().is_empty());
    }

    #[test]
    fn locked_says_nothing_and_unlocking_carries_on() {
        let (mut b, w, v) = allowed(vec![login("Linear", "sam", "https://linear.app", false)]);
        b.lock();
        assert_eq!(w.all()[0]["status"], "locked");
        b.said(1, Said::Look { id: 1, form: form("https://linear.app/login", ALL), active: true }, None);
        assert_eq!(w.all()[0]["lit"], false);
        let acts = b.said(1, want("https://linear.app/login", ALL), None);
        assert!(matches!(&acts[..], [Act::Unlock { who, pid: 100 }] if who == "Ardia is waiting to sign in to linear.app"));
        assert!(b.is_waiting() && w.all().is_empty());
        assert!(matches!(b.sync(&v)[..], [Act::Filled]));
        assert_eq!(w.fills().len(), 1);
        assert!(b.sync(&v).is_empty(), "once");
        // "Not now".
        b.lock();
        b.said(1, want("https://linear.app/login", ALL), None);
        b.give_up();
        assert!(b.sync(&v).is_empty() && w.fills().is_empty());
    }

    #[test]
    fn the_password_follows_the_user_name_to_the_next_page() {
        let (mut b, w, v) = allowed(vec![login("Google", "sam@gmail.example", "https://accounts.google.com", false)]);
        b.said(1, want("https://accounts.google.com/identifier", USER), Some(&v));
        let m = w.fills();
        assert!(m[0]["user"] == "sam@gmail.example" && m[0].get("pass").is_none(), "no password before there's a field for it");
        // Another browser, or another site, in between gets nothing.
        let other = Wire::default();
        b.joined(2, Browser::Zen, 200, Box::new(other.clone()));
        b.said(1, Said::Look { id: 1, form: form("https://linear.app/login", PASS), active: true }, Some(&v));
        assert!(w.fills().is_empty());
        assert!(matches!(b.said(1, Said::Look { id: 2, form: form("https://accounts.google.com/pwd", PASS), active: true }, Some(&v))[..], [Act::Filled]));
        assert_eq!(w.fills()[0]["pass"], "pw-Google");
        // Once. Looking again fills nothing.
        b.said(1, Said::Look { id: 3, form: form("https://accounts.google.com/pwd", PASS), active: true }, Some(&v));
        assert!(w.fills().is_empty() && other.fills().is_empty());
    }

    #[test]
    fn the_code_is_the_login_that_was_just_used() {
        let mut two = vec![login("GitHub", "octo", "https://github.com", true), login("GitHub work", "octo-work", "https://github.com", true)];
        two[1].totp = "KRUGS4ZANFZSAYJA".into();
        two.push(login("GitHub bot", "bot", "https://github.com", false));
        let (mut b, w, v) = allowed(two);
        // Which one? Nobody knows yet, and the bot has no code.
        let acts = b.said(1, want("https://github.com/2fa", CODE), Some(&v));
        let [Act::Choose(f)] = &acts[..] else { panic!("{acts:?}") };
        assert_eq!((f.logins.len(), f.fills(&v.entries[1])), (2, Some("Fill code")));
        let f = Front { form: Some(form("https://github.com/login", ALL)), ..f.clone() };
        b.fill_front(&f, v.entries[1].id, &v);
        w.all();
        // The code page is never filled by itself.
        b.said(1, Said::Look { id: 1, form: form("https://github.com/2fa", CODE), active: true }, Some(&v));
        assert!(w.fills().is_empty());
        b.said(1, want("https://github.com/2fa", CODE), Some(&v));
        let m = &w.fills()[0];
        assert_eq!(m["code"], Totp::parse("KRUGS4ZANFZSAYJA").unwrap().now().0);
        assert!(m.get("pass").is_none() && m.get("user").is_none());
    }

    #[test]
    fn open_and_fill_waits_for_the_page() {
        let (mut b, w, v) = allowed(vec![login("Linear", "sam", "https://linear.app", false), login("Linear old", "old", "https://linear.app", false)]);
        assert!(b.can_open_in("com.ardia.browser") && !b.can_open_in("com.google.Chrome"));
        b.expect(v.entries[1].id);
        b.said(1, Said::Look { id: 1, form: form("https://github.com/login", ALL), active: true }, Some(&v));
        // Another tab of the same site, loading behind this one.
        b.said(1, Said::Look { id: 1, form: form("https://linear.app/login", ALL), active: false }, Some(&v));
        assert!(w.fills().is_empty());
        b.said(1, Said::Look { id: 2, form: form("https://linear.app/login", ALL), active: true }, Some(&v));
        assert_eq!(w.fills()[0]["user"], "old");
        b.said(1, Said::Look { id: 3, form: form("https://linear.app/login", ALL), active: true }, Some(&v));
        assert!(w.fills().is_empty(), "once");
        b.expect(v.entries[1].id);
        b.lock();
        b.sync(&v);
        b.said(1, Said::Look { id: 4, form: form("https://linear.app/login", ALL), active: true }, Some(&v));
        assert!(w.fills().is_empty(), "locking forgets it");
    }

    #[test]
    fn the_site_in_front() {
        let (mut b, w, v) = allowed(vec![login("GitHub", "octo", "https://github.com", true), login("Linear", "sam", "https://linear.app", false)]);
        assert!(!b.ask_front(Some(999)), "another app is in front");
        assert!(b.front_ready() && b.take_seen().is_none());
        assert!(b.ask_front(Some(100)));
        let id = w.all()[0]["id"].as_u64().unwrap();
        assert!(!b.front_ready());
        b.said(1, Said::Front { id: id + 9, focused: true, url: "https://linear.app/".into(), form: None }, Some(&v));
        assert!(!b.front_ready(), "an answer to another question");
        b.said(1, Said::Front { id, focused: true, url: "https://github.com/login".into(), form: Some(form("https://github.com/login", ALL)) }, Some(&v));
        assert!(b.front_ready());
        let seen = b.take_seen().unwrap();
        let f = b.front(seen.clone(), &v).unwrap();
        assert_eq!((f.logins.as_slice(), f.fills(&v.entries[0]), b.pid(&f)), (&[v.entries[0].id][..], Some("Fill"), Some(100)));
        assert_eq!(f.fills(&v.entries[1]), None, "a login for elsewhere is never filled here");
        // Signed in already: the login is offered, with nothing to fill.
        let f = b.front(Seen { form: None, ..seen.clone() }, &v).unwrap();
        assert_eq!(f.fills(&v.entries[0]), None);
        assert!(b.fill_front(&f, v.entries[0].id, &v).is_empty());
        assert!(b.front(Seen { form: None, url: "https://example.com/".into(), ..seen }, &v).is_none());
    }

    #[test]
    fn a_page_with_no_room_gets_it_on_the_clipboard() {
        let (mut b, w, v) = allowed(vec![login("Linear", "sam", "https://linear.app", false)]);
        b.said(1, want("https://linear.app/login", ALL), Some(&v));
        let id = w.fills()[0]["id"].as_u64().unwrap();
        assert!(matches!(b.said(1, Said::Filled { id, ok: false }, Some(&v))[..], [Act::CopyInstead(l)] if l == v.entries[0].id));
        assert!(b.said(1, Said::Filled { id, ok: false }, Some(&v)).is_empty(), "nobody can ask for it twice");
    }

    #[test]
    fn an_old_extension_restarts_once() {
        let (mut b, w, v) = allowed(vec![]);
        let old = || Said::Hello { token: Hidden::default(), version: "0.0.1".into() };
        b.said(1, old(), Some(&v));
        assert_eq!(w.all()[0]["tell"], "reload");
        b.said(1, old(), Some(&v));
        assert_eq!(w.all()[0]["tell"], "status");
        assert!(b.is_old(Browser::Ardia));
    }
}
