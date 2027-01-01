//! The whole app's state. It lives inside the lumen view; the GPUI shell
//! reads it for the title bar and drives the timers.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use uuid::Uuid;
use wardlight_vault::search::SortBy;
use wardlight_vault::time::now_ms;
use wardlight_vault::{Entry, Error, KdfParams, Session, Vault, VaultFile};
use zeroize::Zeroizing;

use crate::clip::Clip;
use crate::config::{Paths, Settings, ThemePref};
use crate::agent::Agent;
use crate::biometric;
use crate::browser::{Act as BrowserAct, Browsers};
use crate::enclave;
use crate::keychain;
use crate::live::{Live, Tunnels};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Passwords,
    SshKeys,
    SshHosts,
    Backups,
    Settings,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::Passwords, Section::SshHosts, Section::SshKeys, Section::Backups, Section::Settings];
    /// What the sidebar lists; Settings sits at its foot.
    pub const NAV: [Section; 4] = [Section::Passwords, Section::SshHosts, Section::SshKeys, Section::Backups];

    pub fn name(self) -> &'static str {
        match self {
            Section::Passwords => "Logins",
            Section::SshKeys => "SSH keys",
            Section::SshHosts => "Servers",
            Section::Backups => "Backups",
            Section::Settings => "Settings",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Section::Passwords => "passwords",
            Section::SshKeys => "ssh keys",
            Section::SshHosts => "ssh hosts",
            Section::Backups => "backups",
            Section::Settings => "settings",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Section::Passwords => "user-round",
            Section::SshKeys => "key-round",
            Section::SshHosts => "server",
            Section::Backups => "archive",
            Section::Settings => "sliders-horizontal",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Section::Passwords => "1",
            Section::SshKeys => "3",
            Section::SshHosts => "2",
            Section::Backups => "4",
            Section::Settings => ",",
        }
    }
}

/// The unlock screen's ward: what the tick ring is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ward {
    Rest,
    /// Argon2 is running.
    Deriving {
        since: f64,
    },
    Fail {
        since: f64,
    },
    Success {
        since: f64,
    },
}

type UnlockJob = mpsc::Receiver<Result<(Vault, Session), Error>>;
type CreateJob = mpsc::Receiver<Result<Session, Error>>;

/// How a fingerprint prompt on the lock screen ended.
pub enum Finger {
    /// The system says it's them; the key is in the keychain.
    Verified,
    /// The Secure Enclave gave the vault key back.
    Key(Zeroizing<Vec<u8>>),
    Cancelled,
    /// The fingerprints on this Mac changed since the key was sealed.
    Changed,
    Failed(String),
}

#[derive(Default)]
pub struct UnlockForm {
    pub password: Zeroizing<String>,
    pub error: Option<String>,
    pub job: Option<UnlockJob>,
    /// Decrypted and waiting for the success animation to finish.
    pub ready: Option<(Vault, Session)>,
    /// A fingerprint prompt is up.
    pub bio: Option<mpsc::Receiver<Finger>>,
    /// The lock screen already asked for a fingerprint by itself once.
    pub bio_asked: bool,
    /// Focus the master password field once when shown.
    pub focused_once: bool,
}

#[derive(Default)]
pub struct CreateForm {
    pub password: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    pub remember: bool,
    pub error: Option<String>,
    pub job: Option<CreateJob>,
    pub focused_once: bool,
}

/// An entry being edited (or created).
pub struct Draft {
    pub entry: Entry,
    pub is_new: bool,
    pub password: Zeroizing<String>,
    pub notes: Zeroizing<String>,
    pub totp: Zeroizing<String>,
    pub folder: String,
    pub error: Option<String>,
    /// Snapshot of original fields for unsaved-changes detection.
    pub snapshot: (String, String, String, String, String, String, String, Vec<String>, bool),
    pub focus: u8,
}

impl Draft {
    pub fn of(e: &Entry, is_new: bool) -> Self {
        let folder = e.folder.clone().unwrap_or_default();
        let snapshot = (
            e.title.clone(),
            e.username.clone(),
            e.password.expose().to_owned(),
            e.url.clone(),
            e.totp.expose().to_owned(),
            folder.clone(),
            e.notes.expose().to_owned(),
            e.tags.clone(),
            e.favorite,
        );
        Self {
            entry: e.clone(),
            is_new,
            password: Zeroizing::new(e.password.expose().to_owned()),
            notes: Zeroizing::new(e.notes.expose().to_owned()),
            totp: Zeroizing::new(e.totp.expose().to_owned()),
            folder,
            error: None,
            snapshot,
            focus: 2,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.entry.title != self.snapshot.0
            || self.entry.username != self.snapshot.1
            || self.password.as_str() != self.snapshot.2
            || self.entry.url != self.snapshot.3
            || self.totp.as_str() != self.snapshot.4
            || self.folder != self.snapshot.5
            || self.notes.as_str() != self.snapshot.6
            || self.entry.tags != self.snapshot.7
            || self.entry.favorite != self.snapshot.8
    }
}

#[derive(Default)]
pub struct PasswordsView {
    pub query: String,
    /// 0 all, 1 favorites, 2 has a one-time code, 3 needs fixing.
    pub filter: u8,
    pub sort: u8,
    pub folder: Option<String>,
    pub tag: Option<String>,
    pub selected: Option<Uuid>,
    pub reveal: bool,
    pub revealed_at: Option<f64>,
    pub history_open: bool,
    pub draft: Option<Draft>,
    /// Narrow layout: showing the detail pane.
    pub detail: bool,
    pub confirm_delete: bool,
    pub confirm_discard: bool,
    /// Which field was just copied and when (`ui.time()`), for brief chip feedback.
    pub copied: Option<(&'static str, f64)>,
    /// When the list (re)appeared, for the staggered entrance.
    pub shown_at: f64,
    /// Scroll the selected list row into view on the next frame.
    pub scroll_to_selected: bool,
}

impl PasswordsView {
    pub fn sort_by(&self) -> SortBy {
        match self.sort {
            1 => SortBy::Updated,
            2 => SortBy::Created,
            _ => SortBy::Title,
        }
    }
}

/// What a file dialog is for. The view asks with [`App::pick`]; the GPUI
/// shell runs the dialog (rfd) and hands the path back in [`App::picked`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFor {
    ImportKey,
    ExportKey,
    BackupExport,
    BackupImport,
    BackupDir,
}

#[derive(Clone, Debug)]
pub struct PickRequest {
    pub purpose: PickFor,
    pub kind: PickKind,
    pub title: String,
    pub dir: Option<PathBuf>,
    /// Suggested file name (save dialogs).
    pub name: Option<String>,
    /// (label, extensions without dots)
    pub filters: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    Open,
    Save,
    Folder,
}

impl PickRequest {
    pub fn new(purpose: PickFor, kind: PickKind, title: impl Into<String>) -> Self {
        Self { purpose, kind, title: title.into(), dir: None, name: None, filters: Vec::new() }
    }
    pub fn dir(mut self, d: Option<PathBuf>) -> Self {
        self.dir = d;
        self
    }
    pub fn name(mut self, n: impl Into<String>) -> Self {
        self.name = Some(n.into());
        self
    }
    pub fn filter(mut self, label: &str, exts: &[&str]) -> Self {
        self.filters.push((label.into(), exts.iter().map(|e| e.to_string()).collect()));
        self
    }
}

type KeyJob = mpsc::Receiver<Result<wardlight_ssh::keys::KeyPair, String>>;

/// The "generate key" dialog.
pub struct GenForm {
    /// Frames left to pull focus to the first field (the dialog focuses its
    /// last button on open, so ask on the first two frames).
    pub focus: u8,
    pub name: String,
    pub comment: String,
    /// 0 ed25519, 1 RSA 4096.
    pub kind: u8,
    pub error: Option<String>,
    pub job: Option<KeyJob>,
    pub started: f64,
}

/// The "import key" dialog, after a file was picked.
pub struct ImportForm {
    /// Frames left to pull focus to the first field (the dialog focuses its
    /// last button on open, so ask on the first two frames).
    pub focus: u8,
    pub path: PathBuf,
    pub text: Zeroizing<String>,
    pub name: String,
    pub encrypted: bool,
    pub passphrase: Zeroizing<String>,
    pub error: Option<String>,
}

/// The "export private key" dialog.
pub struct ExportForm {
    /// Frames left to pull focus to the first field (the dialog focuses its
    /// last button on open, so ask on the first two frames).
    pub focus: u8,
    pub key: Uuid,
    pub path: String,
    pub passphrase: Zeroizing<String>,
    pub overwrite: bool,
    pub error: Option<String>,
}

/// Rename (and delete) dialog.
pub struct RenameForm {
    /// Frames left to pull focus to the first field (the dialog focuses its
    /// last button on open, so ask on the first two frames).
    pub focus: u8,
    pub key: Uuid,
    pub name: String,
    pub comment: String,
    pub confirm_delete: bool,
}

#[derive(Default)]
pub struct KeysView {
    pub query: String,
    pub selected: Option<Uuid>,
    pub detail: bool,
    pub shown_at: f64,
    pub copied: Option<(&'static str, f64)>,
    pub scroll_to_selected: bool,
    pub generate: Option<GenForm>,
    pub import: Option<ImportForm>,
    pub export: Option<ExportForm>,
    pub rename: Option<RenameForm>,
}

/// A host being edited (or created).
pub struct HostDraft {
    pub host: wardlight_vault::SshHost,
    pub is_new: bool,
    pub port: String,
    pub identity: String,
    /// Extra options, one `Key value` per line.
    pub options: String,
    pub error: Option<String>,
    pub focus: u8,
    pub snapshot: (String, String, String, String, Option<Uuid>, String, String, String, Vec<String>),
}

impl HostDraft {
    pub fn is_dirty(&self) -> bool {
        self.host.alias != self.snapshot.0
            || self.host.hostname != self.snapshot.1
            || self.port != self.snapshot.2
            || self.host.user != self.snapshot.3
            || self.host.key_id != self.snapshot.4
            || self.identity != self.snapshot.5
            || self.host.jump_host != self.snapshot.6
            || self.options != self.snapshot.7
            || self.host.tags != self.snapshot.8
    }
}

/// Hosts found in ~/.ssh/config, waiting for the user to pick.
pub struct HostImport {
    /// (host, selected, an alias like it is already in the vault)
    pub found: Vec<(wardlight_vault::SshHost, bool, bool)>,
    pub path: PathBuf,
}

/// The "write to ~/.ssh/config" preview.
pub struct WriteForm {
    pub path: PathBuf,
    pub new_text: String,
    pub lines: Vec<wardlight_ssh::diff::Line>,
    pub pending: wardlight_ssh::config::Pending,
    /// Lines of the file outside the managed block.
    pub other_lines: usize,
    /// Linked vault keys with no key file on disk (left out of the block).
    pub missing_keys: Vec<String>,
    pub backup: bool,
    pub error: Option<String>,
}

/// `~/.ssh/config` as last read, for the pending-changes markers.
pub struct ConfigCache {
    pub path: PathBuf,
    pub text: Result<String, String>,
    pub read_at: f64,
}

/// A tunnel being added to a server.
#[derive(Default)]
pub struct TunnelDraft {
    pub name: String,
    pub local: String,
    pub remote: String,
    pub error: Option<String>,
    pub focus: u8,
}

/// Something wrong with a login's password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    Weak,
    /// Used for this many other logins too.
    Reused(usize),
}

/// Logins whose password needs changing.
pub fn assess(vault: &Vault) -> HashMap<Uuid, Issue> {
    use wardlight_vault::generator::{Strength, strength};
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for e in vault.entries.iter().filter(|e| !e.password.is_empty()) {
        *uses.entry(e.password.expose()).or_default() += 1;
    }
    vault
        .entries
        .iter()
        .filter(|e| !e.password.is_empty())
        .filter_map(|e| match uses[e.password.expose()] {
            n if n > 1 => Some((e.id, Issue::Reused(n - 1))),
            _ if matches!(strength(e.password.expose()), Strength::VeryWeak | Strength::Weak) => Some((e.id, Issue::Weak)),
            _ => None,
        })
        .collect()
}

#[derive(Default)]
pub struct HostsView {
    /// The map instead of the list and a server's page.
    pub map: bool,
    pub tunnel: Option<TunnelDraft>,
    /// A saved command being added, and frames left to focus its field.
    pub command: Option<(String, u8)>,
    /// A terminal is being opened; macOS may be asking about it.
    pub launching: Option<mpsc::Receiver<Result<(), String>>>,
    /// Connect to this server once the SSH config is set up.
    pub then_connect: Option<Uuid>,
    pub query: String,
    pub tag: Option<String>,
    pub selected: Option<Uuid>,
    pub detail: bool,
    pub shown_at: f64,
    pub draft: Option<HostDraft>,
    pub confirm_delete: bool,
    pub confirm_discard: bool,
    pub copied: Option<(&'static str, f64)>,
    pub scroll_to_selected: bool,
    pub import: Option<HostImport>,
    pub write: Option<WriteForm>,
    pub config: Option<ConfigCache>,
    /// Pending config changes, by alias (from the cache).
    pub pending: wardlight_ssh::config::Pending,
    /// Screenshot mode: open the write preview on the first frame.
    pub auto_write: bool,
}

/// Where an import came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportSource {
    /// A `.wardlight` backup (or a vault file).
    Wardlight,
    Bitwarden,
    Csv,
}

type OpenJob = mpsc::Receiver<Result<wardlight_vault::backup::BackupPayload, Error>>;

pub enum ImportStep {
    /// A backup sealed under another password.
    Password { bytes: Zeroizing<Vec<u8>>, password: Zeroizing<String>, error: Option<String>, job: Option<OpenJob>, focus: u8 },
    /// CSV: which column is which.
    Columns { table: wardlight_vault::import::CsvTable, map: wardlight_vault::import::ColumnMap },
    Review {
        incoming: Vault,
        plan: wardlight_vault::merge::MergePlan,
        /// Replace the vault instead of merging (backups only).
        replace: bool,
        manifest: Option<wardlight_vault::backup::Manifest>,
        skipped: Vec<String>,
    },
}

pub struct ImportFlow {
    pub path: PathBuf,
    pub source: ImportSource,
    pub step: ImportStep,
}

type ExportJob = mpsc::Receiver<Result<Vec<u8>, Error>>;

/// The export dialog.
pub struct BackupExport {
    /// 0 encrypted with the master password, 1 with its own password,
    /// 2 plain JSON, 3 plain CSV.
    pub kind: u8,
    pub password: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    /// Plain exports: "I understand this isn't encrypted".
    pub plain_ok: bool,
    pub error: Option<String>,
    /// Encrypting with its own password runs Argon2 off the UI thread.
    pub job: Option<ExportJob>,
    /// Bytes waiting for the save dialog's answer.
    pub ready: Option<Zeroizing<Vec<u8>>>,
}

/// One scheduled backup in the timeline.
pub struct TimelineItem {
    pub path: PathBuf,
    pub at: i64,
    /// Items inside (None if it didn't open with this vault's key).
    pub items: Option<usize>,
}

#[derive(Default)]
pub struct BackupsView {
    pub import: Option<ImportFlow>,
    pub export: Option<BackupExport>,
    pub timeline: Vec<TimelineItem>,
    pub timeline_read_at: Option<f64>,
    /// The last scheduled backup failed with this.
    pub auto_error: Option<String>,
    /// A backup was just written (export or schedule): play the moment.
    pub written: bool,
    pub written_at: Option<f64>,
}

type ChangeJob = mpsc::Receiver<Result<Session, Error>>;

/// The "change master password" dialog.
pub struct ChangeForm {
    pub current: Zeroizing<String>,
    pub new: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    pub error: Option<String>,
    pub job: Option<ChangeJob>,
    pub focus: u8,
}

/// Sub-pages in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Security,
    Integrations,
    Backups,
}

impl SettingsTab {
    pub fn from_slug(s: &str) -> Option<Self> {
        match s {
            "general" | "appearance" => Some(Self::General),
            "security" => Some(Self::Security),
            "integrations" | "browsers" | "extensions" | "apps" => Some(Self::Integrations),
            "backups" | "updates" => Some(Self::Backups),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct SettingsView {
    pub tab: SettingsTab,
    pub change: Option<ChangeForm>,
    /// Expanded how-to guides in Extensions & Apps (e.g. `"ardia"`, `"ssh"`).
    pub guides: HashSet<&'static str>,
    /// Last copied snippet key and timestamp for `✓ Copied` feedback.
    pub copied: Option<(&'static str, f64)>,
}

/// First-item lighting (v2-illustrations), per list: was it empty last
/// frame, and when did it get its first item.
#[derive(Default)]
pub struct Lights {
    was_empty: [bool; 3],
    at: [Option<f64>; 3],
}

impl Lights {
    /// Call each frame with whether the list is empty. Returns when the
    /// lighting started, while it should still show.
    pub fn update(&mut self, i: usize, empty: bool, now: f64) -> Option<f64> {
        if self.was_empty[i] && !empty {
            self.at[i] = Some(now);
        }
        self.was_empty[i] = empty;
        self.at[i].filter(|t| now - t < 1.4)
    }
}

pub struct Open {
    pub vault: Vault,
    pub session: Session,
    pub section: Section,
    pub pw: PasswordsView,
    pub keys: KeysView,
    pub hosts: HostsView,
    pub backups: BackupsView,
    pub prefs: SettingsView,
    pub lights: Lights,
    /// Logins to fix, kept up to date with the vault.
    pub health: HashMap<Uuid, Issue>,
    /// `~/.ssh` (a scratch folder in `--demo`).
    pub ssh_dir: PathBuf,
    /// Where our SSH agent listens, when it's running.
    pub agent_socket: Option<PathBuf>,
    pub saved_at: i64,
    pub save_error: Option<String>,
}

pub enum Phase {
    Onboarding(CreateForm),
    Locked(UnlockForm),
    Open(Box<Open>),
}

/// Colors for the GPUI title bar, taken from the active lumen theme.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chrome {
    pub dark: bool,
    pub bg: u32,
    pub fg: u32,
    pub muted: u32,
    pub line: u32,
    pub field: u32,
    pub accent: u32,
    pub ok: u32,
    pub core: u32,
}

pub struct App {
    pub paths: Paths,
    pub file: VaultFile,
    pub settings: Settings,
    pub phase: Phase,
    pub ward: Ward,
    pub clip: Clip,
    pub activity: Rc<Cell<Instant>>,
    pub chrome: Chrome,
    pub palette: bool,
    pub demo: bool,
    /// The light/dark preference changed; the shell rebuilds the view.
    pub theme_changed: bool,
    /// Last applied theme preference (to notice changes).
    pub applied_theme: ThemePref,
    /// The translucency the current view was built with (it needs a rebuild too).
    pub applied_translucent: bool,
    /// Narrow window, set by the view each frame (the title bar reads it).
    pub narrow: bool,
    /// A file dialog the shell should open.
    pub pick: Option<PickRequest>,
    /// The answer: `None` path means cancelled.
    pub picked: Option<(PickFor, Option<PathBuf>)>,
    /// Screenshot mode (`--demo --open`): the section to show after unlock.
    pub open_at: Option<Section>,
    /// Screenshot mode: the server whose page to open, or `list`.
    pub open_host: Option<String>,
    /// Screenshot mode: open the "write config" preview on SSH Hosts.
    pub auto_write: bool,
    /// Screenshot mode: how far down to scroll Settings.
    pub settings_at: Option<f32>,
    /// Screenshot mode: which Settings tab to open on.
    pub open_settings_tab: Option<SettingsTab>,
    pub updater: crate::update::Updater,
    pub generator: crate::ui::generator::Generator,
    /// ⌘K: the query, the selected row, focus frames, and the last query
    /// (selection resets when it changes).
    pub palette_query: String,
    pub palette_sel: usize,
    pub palette_focus: u8,
    pub palette_last: String,
    /// Open this host in the terminal (⌘↵ in the palette).
    pub terminal_request: Option<Uuid>,
    /// Serves the vault's keys to `ssh`.
    pub agent: Option<Agent>,
    /// Why the agent isn't running.
    pub agent_error: Option<String>,
    /// Which servers answer and have sessions open.
    pub live: Live,
    /// Open tunnels. They outlive a lock, like any other open connection.
    pub tunnels: Tunnels,
    /// macOS: no title bar of our own, the window's buttons float over the
    /// sidebar.
    pub mac_chrome: bool,
    /// Things to tell the person that happened outside a frame: title, text.
    pub notices: Vec<(String, String)>,
    /// Why the quick access shortcut doesn't work.
    pub quick_error: Option<String>,
    /// Connected browsers.
    pub browsers: Browsers,
    /// What came of them while the vault opened or changed, for the shell.
    pub browser_acts: Vec<BrowserAct>,
    /// Opening a login's site fills it too, because the default browser is
    /// connected. The shell keeps this up to date.
    pub opens_and_fills: bool,
    /// Who is waiting, and for what: shown on the lock screen.
    pub unlock_for: Option<String>,
}

impl App {
    pub fn new(paths: Paths, demo: bool) -> Self {
        let settings = Settings::load(&paths.settings);
        let file = VaultFile::new(&paths.vault);
        let phase = if file.exists() { Phase::Locked(UnlockForm::default()) } else { Phase::Onboarding(CreateForm::default()) };
        Self {
            applied_theme: settings.theme,
            applied_translucent: settings.translucent,
            paths,
            file,
            settings,
            phase,
            ward: Ward::Rest,
            clip: Clip::new(),
            activity: Rc::new(Cell::new(Instant::now())),
            chrome: Chrome::default(),
            palette: false,
            demo,
            theme_changed: false,
            narrow: false,
            pick: None,
            picked: None,
            open_at: None,
            open_host: None,
            auto_write: false,
            settings_at: None,
            open_settings_tab: None,
            updater: crate::update::Updater::new(),
            generator: Default::default(),
            palette_query: String::new(),
            palette_sel: 0,
            palette_focus: 2,
            palette_last: String::new(),
            terminal_request: None,
            agent: None,
            agent_error: None,
            live: Live::default(),
            tunnels: Tunnels::default(),
            mac_chrome: false,
            notices: Vec::new(),
            quick_error: None,
            browsers: Browsers::default(),
            browser_acts: Vec::new(),
            opens_and_fills: false,
            unlock_for: None,
        }
    }

    /// The title bar's trail, where there is one (Windows and Linux).
    pub fn crumb(&self) -> String {
        self.open().map(|o| o.section.name().to_owned()).unwrap_or_default()
    }

    pub fn health_count(&self) -> usize {
        self.open().map_or(0, |o| o.health.len())
    }

    pub fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open(_))
    }

    pub fn open(&self) -> Option<&Open> {
        match &self.phase {
            Phase::Open(o) => Some(o),
            _ => None,
        }
    }

    pub fn open_mut(&mut self) -> Option<&mut Open> {
        match &mut self.phase {
            Phase::Open(o) => Some(o),
            _ => None,
        }
    }

    pub fn save_settings(&mut self) {
        let _ = self.settings.save(&self.paths.settings);
    }

    /// Screenshot mode: unlock the demo vault without typing.
    pub fn auto_unlock(&mut self, password: &str) {
        if let Phase::Locked(form) = &mut self.phase {
            form.password = Zeroizing::new(password.to_owned());
        }
        self.start_unlock(0.0);
    }

    /// Starts deriving the key on a worker thread.
    pub fn start_unlock(&mut self, now: f64) {
        let Phase::Locked(form) = &mut self.phase else { return };
        if form.job.is_some() || form.password.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let file = self.file.clone();
        let pw = Zeroizing::new(form.password.as_str().to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(file.unlock(&pw));
        });
        form.job = Some(rx);
        form.error = None;
        self.ward = Ward::Deriving { since: now };
    }

    /// Unlocks with the key saved in the OS keychain.
    pub fn unlock_with_keychain(&mut self, now: f64) -> bool {
        let Some(raw) = keychain::load(self.file.path()) else { return false };
        self.unlock_with_raw(&raw, now)
    }

    /// Unlocks with a saved copy of the vault key.
    fn unlock_with_raw(&mut self, raw: &[u8], now: f64) -> bool {
        match self.file.unlock_with_key(raw) {
            Ok(done) => {
                if let Phase::Locked(form) = &mut self.phase {
                    form.ready = Some(done);
                }
                self.ward = Ward::Success { since: now };
                true
            }
            Err(_) => {
                // Stale key (password changed elsewhere): forget it.
                keychain::forget(self.file.path());
                enclave::forget(self.file.path());
                false
            }
        }
    }

    /// Saves the open vault's key the way the settings ask for: sealed to the
    /// Secure Enclave behind Touch ID where the Mac can, in the keychain
    /// otherwise, and never in both.
    pub fn remember_key(&self) -> Result<(), String> {
        let path = self.file.path();
        if self.demo || !self.settings.remember_device {
            return Ok(());
        }
        let Some(raw) = self.open().map(|o| o.session.key().to_raw()) else { return Ok(()) };
        if self.settings.biometric && enclave::ready() {
            enclave::store(path, &raw)?;
            keychain::forget(path);
        } else {
            keychain::store(path, &raw)?;
            enclave::forget(path);
        }
        Ok(())
    }

    pub fn forget_key(&self) {
        keychain::forget(self.file.path());
        enclave::forget(self.file.path());
    }

    pub fn keychain_available(&self) -> bool {
        self.settings.remember_device && !self.demo
    }

    /// Fingerprint unlock is on: the keychain key is used only after the
    /// system's check passes (never through the plain keychain button).
    pub fn biometric_gate(&self) -> bool {
        self.keychain_available() && self.settings.biometric
    }

    /// The sensor to offer on the lock screen, if the gate is on and the
    /// device has one.
    pub fn biometric(&self) -> Option<biometric::Kind> {
        if self.biometric_gate() { biometric::kind() } else { None }
    }

    /// Puts up the system's fingerprint prompt on a worker thread.
    pub fn start_biometric(&mut self) {
        if self.biometric().is_none() {
            return;
        }
        let Phase::Locked(form) = &mut self.phase else { return };
        if form.bio.is_some() || form.job.is_some() || form.ready.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let path = self.file.path().to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(if enclave::stored(&path) {
                match enclave::load(&path, biometric::UNLOCK_REASON) {
                    Ok(key) => Finger::Key(key),
                    Err(enclave::Denied::Cancelled) => Finger::Cancelled,
                    Err(enclave::Denied::Changed) => Finger::Changed,
                    Err(enclave::Denied::Failed) => Finger::Failed("Touch ID didn't verify.".into()),
                }
            } else {
                match biometric::verify_unlock() {
                    biometric::Outcome::Verified => Finger::Verified,
                    biometric::Outcome::Cancelled => Finger::Cancelled,
                    biometric::Outcome::Failed(e) => Finger::Failed(e),
                }
            });
        });
        form.bio = Some(rx);
        form.bio_asked = true;
        form.error = None;
    }

    /// Polls background work; call every frame. Returns true while busy.
    pub fn poll(&mut self, now: f64) -> bool {
        let mut opened: Option<(Vault, Session)> = None;
        let mut created: Option<(Session, bool)> = None;
        let mut bio_ok = false;
        let mut bio_key: Option<Zeroizing<Vec<u8>>> = None;
        let mut bio_changed = false;
        let busy = match &mut self.phase {
            Phase::Locked(form) => {
                if let Some(rx) = &form.bio {
                    match rx.try_recv() {
                        Ok(Finger::Verified) => {
                            form.bio = None;
                            bio_ok = true;
                        }
                        Ok(Finger::Key(key)) => {
                            form.bio = None;
                            bio_key = Some(key);
                        }
                        Ok(Finger::Changed) => {
                            form.bio = None;
                            bio_changed = true;
                            form.error = Some("The fingerprints on this Mac changed. Type your master password once to use Touch ID again.".into());
                            self.ward = Ward::Fail { since: now };
                        }
                        Ok(Finger::Cancelled) | Err(mpsc::TryRecvError::Disconnected) => form.bio = None,
                        Ok(Finger::Failed(msg)) => {
                            form.bio = None;
                            form.error = Some(msg);
                            self.ward = Ward::Fail { since: now };
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
                if let Some(rx) = &form.job {
                    match rx.try_recv() {
                        Ok(Ok(done)) => {
                            form.job = None;
                            form.ready = Some(done);
                            form.password = Zeroizing::default();
                            self.ward = Ward::Success { since: now };
                        }
                        Ok(Err(e)) => {
                            form.job = None;
                            form.password = Zeroizing::default();
                            form.error = Some(match e {
                                Error::WrongPassword => "That's not the master password.".into(),
                                other => other.to_string(),
                            });
                            self.ward = Ward::Fail { since: now };
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => form.job = None,
                    }
                }
                // Let the flare play, then open.
                if let Ward::Success { since } = self.ward
                    && now - since > 0.55
                {
                    opened = form.ready.take();
                }
                form.job.is_some() || form.bio.is_some() || matches!(self.ward, Ward::Success { .. } | Ward::Fail { .. } | Ward::Deriving { .. })
            }
            Phase::Onboarding(form) => {
                if let Some(rx) = &form.job {
                    match rx.try_recv() {
                        Ok(Ok(session)) => {
                            form.job = None;
                            created = Some((session, form.remember));
                        }
                        Ok(Err(e)) => {
                            form.job = None;
                            form.error = Some(e.to_string());
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => form.job = None,
                    }
                }
                form.job.is_some()
            }
            Phase::Open(_) => false,
        };
        if bio_changed {
            enclave::forget(self.file.path());
        }
        if (bio_ok && !self.unlock_with_keychain(now) || bio_key.is_some_and(|k| !self.unlock_with_raw(&k, now)))
            && let Phase::Locked(form) = &mut self.phase
        {
            form.error = Some("The saved key is missing or out of date. Use your master password.".into());
        }
        if let Some((vault, session)) = opened {
            self.enter(vault, session, now);
        }
        if let Some((session, remember)) = created {
            if remember {
                self.settings.remember_device = true;
                self.save_settings();
            }
            self.enter(Vault::default(), session, now);
        }
        busy
    }

    pub fn start_create(&mut self) {
        let Phase::Onboarding(form) = &mut self.phase else { return };
        if form.job.is_some() {
            return;
        }
        if form.password.chars().count() < 8 {
            form.error = Some("Use at least 8 characters. A few random words work well.".into());
            return;
        }
        if *form.password != *form.confirm {
            form.error = Some("The two passwords don't match.".into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        let file = self.file.clone();
        let pw = Zeroizing::new(form.password.as_str().to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(file.create(&pw, KdfParams::DEFAULT, &Vault::default()));
        });
        form.job = Some(rx);
        form.error = None;
    }

    fn enter(&mut self, vault: Vault, session: Session, _now: f64) {
        let selected = vault.entries.iter().find(|e| e.favorite).or(vault.entries.first()).map(|e| e.id);
        self.phase = Phase::Open(Box::new(Open {
            vault,
            session,
            section: self.open_at.take().unwrap_or(Section::Passwords),
            pw: PasswordsView { selected, ..PasswordsView::default() },
            keys: KeysView::default(),
            hosts: HostsView { auto_write: std::mem::take(&mut self.auto_write), map: self.settings.server_map, ..HostsView::default() },
            backups: BackupsView::default(),
            prefs: SettingsView { tab: self.open_settings_tab.take().unwrap_or_default(), ..SettingsView::default() },
            lights: Lights::default(),
            health: HashMap::new(),
            ssh_dir: self.paths.ssh.clone(),
            agent_socket: self.agent.as_ref().map(|a| a.path().to_path_buf()),
            // When the file was last written, not "now".
            saved_at: std::fs::metadata(self.file.path())
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or_else(now_ms),
            save_error: None,
        }));
        if let (Some(name), Phase::Open(o)) = (self.open_host.take(), &mut self.phase)
            && name != "write"
            && !name.starts_with("palette")
        {
            o.hosts.map = false;
            o.hosts.selected = o.vault.ssh_hosts.iter().find(|h| h.alias == name).map(|h| h.id);
        }
        self.ward = Ward::Rest;
        self.activity.set(Instant::now());
        self.unlock_for = None;
        // First unlock on this device, a stale key was dropped, or a keychain
        // copy from before the Secure Enclave was used: save it again.
        let path = self.file.path();
        let sealed = self.settings.biometric && enclave::ready();
        let missing = || if sealed { !enclave::stored(path) } else { keychain::load(path).is_none() };
        if self.settings.remember_device && !self.demo && missing() {
            let _ = self.remember_key();
        }
        self.serve_keys();
    }

    /// The vault opened or changed: the agent gets its keys, and Wardlight's
    /// part of the SSH config its hosts.
    fn serve_keys(&mut self) {
        if let (Some(a), Some(o)) = (&self.agent, self.open()) {
            a.sync(&o.vault);
        }
        if let Some(o) = self.open_mut() {
            o.health = assess(&o.vault);
            crate::ui::keep_ssh_config(o);
        }
        self.sync_browsers();
    }

    /// The vault or the list of allowed browsers changed.
    fn sync_browsers(&mut self) {
        if let Phase::Open(o) = &self.phase {
            self.browser_acts.extend(self.browsers.sync(&o.vault));
        }
    }

    /// The person answered whether a browser may fill logins.
    pub fn allow_browser(&mut self, link: u64, yes: bool) {
        let Some(b) = self.browsers.allow(link, yes) else { return };
        if let Some(o) = self.open_mut() {
            o.vault.browsers.push(b);
            self.persist();
        }
    }

    /// Locks: drops the decrypted vault and the key (both zeroize on drop)
    /// and clears the clipboard if it still holds a secret we copied.
    pub fn lock(&mut self) {
        if !self.is_open() {
            return;
        }
        self.clip.clear_if_ours();
        if let Some(a) = &self.agent {
            a.lock();
        }
        self.browsers.lock();
        self.browser_acts.clear();
        self.palette = false;
        self.generator.open = false;
        self.pick = None;
        self.picked = None;
        self.phase = Phase::Locked(UnlockForm::default());
        self.unlock_for = None;
        self.ward = Ward::Rest;
    }

    /// Writes the vault after a change.
    pub fn persist(&mut self) {
        let file = self.file.clone();
        if let Some(o) = self.open_mut() {
            match file.save(&o.session, &o.vault) {
                Ok(()) => {
                    o.saved_at = now_ms();
                    o.save_error = None;
                }
                Err(e) => o.save_error = Some(e.to_string()),
            }
        }
        self.serve_keys();
    }

    /// Takes the dialog answer if it's for `purpose`.
    pub fn take_picked(&mut self, purpose: PickFor) -> Option<Option<PathBuf>> {
        match &self.picked {
            Some((p, _)) if *p == purpose => self.picked.take().map(|(_, path)| path),
            _ => None,
        }
    }

    /// The folder scheduled backups go to.
    pub fn backup_dir(&self) -> PathBuf {
        self.settings.backup.dir.clone().unwrap_or_else(|| self.paths.backups.clone())
    }

    /// When the next scheduled backup is due (Unix ms), if they're on.
    pub fn next_backup_at(&self) -> Option<i64> {
        let b = &self.settings.backup;
        if !b.enabled || !self.is_open() {
            return None;
        }
        Some(b.last.map_or_else(now_ms, |l| l + b.every_hours.max(1) as i64 * 3_600_000))
    }

    /// Writes a scheduled backup if one is due. Called from the shell's tick.
    pub fn auto_backup_if_due(&mut self) -> bool {
        let Some(due) = self.next_backup_at() else { return false };
        if now_ms() < due {
            return false;
        }
        let dir = self.backup_dir();
        let keep = self.settings.backup.keep.max(1) as usize;
        let Some(o) = self.open_mut() else { return false };
        let res = wardlight_vault::backup::auto_backup(&dir, &o.vault, &o.session, env!("CARGO_PKG_VERSION"), keep);
        o.backups.timeline_read_at = None;
        o.backups.auto_error = res.as_ref().err().map(|e| e.to_string());
        o.backups.written = res.is_ok() && o.section == Section::Backups;
        // Try again in an hour after a failure rather than every second.
        self.settings.backup.last = Some(if res.is_ok() { now_ms() } else { now_ms() - (self.settings.backup.every_hours.max(1) as i64 - 1) * 3_600_000 });
        self.save_settings();
        true
    }

    /// Copies something that isn't secret (public keys, commands): no auto-clear.
    pub fn copy_plain(&mut self, value: &str) -> Result<(), String> {
        self.clip.copy(value, "", Duration::ZERO)
    }

    pub fn copy(&mut self, value: &str, what: &str) -> Result<(), String> {
        let after = Duration::from_secs(self.settings.clipboard_clear_s as u64);
        self.clip.copy(value, what, after)
    }

    /// Seconds of inactivity left before auto-lock, if enabled.
    pub fn lock_in(&self) -> Option<Duration> {
        if self.settings.auto_lock_min == 0 || !self.is_open() {
            return None;
        }
        let limit = Duration::from_secs(self.settings.auto_lock_min as u64 * 60);
        Some(limit.saturating_sub(self.activity.get().elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_app(dir: &std::path::Path) -> App {
        let paths = Paths::in_dir(dir);
        let file = VaultFile::new(&paths.vault);
        let session = file.create("master-password", KdfParams::INSECURE_FAST, &Vault::default()).unwrap();
        let mut app = App::new(paths, false);
        app.enter(Vault { entries: vec![Entry::new("GitHub")], ..Vault::default() }, session, 0.0);
        app
    }

    #[test]
    fn scheduled_backup_runs_when_due_and_not_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = open_app(dir.path());
        assert!(app.next_backup_at().is_none(), "off by default");
        assert!(!app.auto_backup_if_due());
        app.settings.backup.enabled = true;
        assert!(app.next_backup_at().unwrap() <= now_ms(), "the first one is due right away");
        assert!(app.auto_backup_if_due());
        let files = wardlight_vault::backup::list_auto_backups(&app.backup_dir()).unwrap();
        assert_eq!(files.len(), 1);
        // Opens with the vault's key and holds the vault.
        let bytes = std::fs::read(&files[0]).unwrap();
        let o = app.open().unwrap();
        let p = wardlight_vault::backup::open_with_session(&bytes, &o.session).unwrap();
        assert_eq!(p.vault.entries[0].title, "GitHub");
        // Not due again for every_hours.
        assert!(!app.auto_backup_if_due());
        let next = app.next_backup_at().unwrap();
        assert!(next > now_ms() + 23 * 3_600_000);
        // The schedule survives a restart (it's in settings.json).
        assert!(Settings::load(&app.paths.settings).backup.last.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_ssh_config_follows_the_vault_once_set_up() {
        use wardlight_ssh::keys::{self, Kind};
        use wardlight_vault::{AgentRule, SshHost};
        let dir = tempfile::Builder::new().prefix("wl").tempdir_in("/tmp").unwrap();
        let mut app = open_app(dir.path());
        let ssh = app.paths.ssh.clone();
        std::fs::create_dir_all(&ssh).unwrap();
        let config = ssh.join("config");
        let mine = "Host *\n    ServerAliveInterval 60\n";
        std::fs::write(&config, mine).unwrap();
        let (agent, _rx) = Agent::start(&ssh).unwrap();
        app.open_mut().unwrap().agent_socket = Some(agent.path().to_path_buf());
        app.agent = Some(agent);
        let key = keys::to_vault(keys::generate(Kind::Ed25519, "c").unwrap(), "Deploy 2026");
        let host = SshHost { alias: "prod".into(), hostname: "prod.example".into(), key_id: Some(key.id), ..SshHost::default() };
        let (k, h) = (key.id, host.id);
        let v = &mut app.open_mut().unwrap().vault;
        v.ssh_keys.push(key);
        v.ssh_hosts.push(host);
        app.persist();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), mine, "untouched until it's set up");

        // Set up: an empty block is enough to say so.
        let block = wardlight_ssh::config::render_block(&[], |_| None);
        std::fs::write(&config, wardlight_ssh::config::apply_block(mine, &block).unwrap()).unwrap();
        app.persist();
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.starts_with(mine));
        assert!(text.contains("Host prod\n") && text.contains("IdentityAgent") && text.contains("wardlight.sock"), "{text}");
        let public = ssh.join("wardlight/deploy-2026.pub");
        assert!(text.contains(public.to_str().unwrap()), "{text}");
        assert!(std::fs::read_to_string(&public).unwrap().starts_with("ssh-ed25519 "));
        assert!(!ssh.join("wardlight/deploy-2026").exists(), "the private key never lands on disk");

        // A key kept out of the agent isn't named, and a deleted server goes.
        app.open_mut().unwrap().vault.ssh_keys.iter_mut().find(|x| x.id == k).unwrap().agent = AgentRule::Off;
        app.persist();
        assert!(!std::fs::read_to_string(&config).unwrap().contains("IdentityAgent"));
        app.open_mut().unwrap().vault.ssh_hosts.retain(|x| x.id != h);
        app.persist();
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.starts_with(mine) && !text.contains("prod"));
    }

    #[test]
    fn finds_passwords_to_fix() {
        let e = |t: &str, p: &str| {
            let mut e = Entry::new(t);
            e.password = p.into();
            e
        };
        let v = Vault { entries: vec![e("a", "correct horse battery 99!x"), e("b", "abc"), e("c", "Zk2$shared-by-two#9"), e("d", "Zk2$shared-by-two#9"), e("e", "")], ..Vault::default() };
        let h = assess(&v);
        assert_eq!(h.len(), 3);
        assert_eq!(h[&v.entries[1].id], Issue::Weak);
        assert_eq!(h[&v.entries[2].id], Issue::Reused(1));
    }

    #[test]
    fn no_backups_while_locked() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = open_app(dir.path());
        app.settings.backup.enabled = true;
        app.lock();
        assert!(app.next_backup_at().is_none());
        assert!(!app.auto_backup_if_due());
    }
}

#[cfg(test)]
mod lights_tests {
    use super::Lights;

    #[test]
    fn lights_once_when_a_list_gets_its_first_item() {
        let mut l = Lights::default();
        // Not empty at unlock: never lights.
        assert_eq!(l.update(0, false, 0.0), None);
        // Empty, then the first item arrives at t=10.
        assert_eq!(l.update(1, true, 1.0), None);
        assert_eq!(l.update(1, false, 10.0), Some(10.0));
        assert_eq!(l.update(1, false, 11.0), Some(10.0));
        assert_eq!(l.update(1, false, 11.5), None, "done after 1.4 s");
        // Deleting everything and adding again lights again.
        assert_eq!(l.update(1, true, 20.0), None);
        assert_eq!(l.update(1, false, 21.0), Some(21.0));
    }
}
