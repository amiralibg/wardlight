//! The whole app's state. It lives inside the lumen view; the GPUI shell
//! reads it for the title bar and drives the timers.

use std::cell::Cell;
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
use crate::biometric;
use crate::keychain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Passwords,
    SshKeys,
    SshHosts,
    Backups,
    Settings,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::Passwords, Section::SshKeys, Section::SshHosts, Section::Backups, Section::Settings];

    pub fn name(self) -> &'static str {
        match self {
            Section::Passwords => "Passwords",
            Section::SshKeys => "SSH Keys",
            Section::SshHosts => "SSH Hosts",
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
            Section::Passwords => "key",
            Section::SshKeys => "key-round",
            Section::SshHosts => "server",
            Section::Backups => "archive",
            Section::Settings => "sliders-horizontal",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Section::Passwords => "1",
            Section::SshKeys => "2",
            Section::SshHosts => "3",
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

#[derive(Default)]
pub struct UnlockForm {
    pub password: Zeroizing<String>,
    pub error: Option<String>,
    pub job: Option<UnlockJob>,
    /// Decrypted and waiting for the success animation to finish.
    pub ready: Option<(Vault, Session)>,
    /// A fingerprint prompt is up.
    pub bio: Option<mpsc::Receiver<biometric::Outcome>>,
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
    /// 0 all, 1 favorites, 2 has a one-time code.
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
    pub pub_expanded: bool,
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

#[derive(Default)]
pub struct HostsView {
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

#[derive(Default)]
pub struct SettingsView {
    pub change: Option<ChangeForm>,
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
    /// `~/.ssh` (a scratch folder in `--demo`).
    pub ssh_dir: PathBuf,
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
    /// Screenshot mode: open the "write config" preview on SSH Hosts.
    pub auto_write: bool,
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
            auto_write: false,
            updater: crate::update::Updater::new(),
            generator: Default::default(),
            palette_query: String::new(),
            palette_sel: 0,
            palette_focus: 2,
            palette_last: String::new(),
            terminal_request: None,
        }
    }

    /// Breadcrumb trail for the title bar (e.g. `passwords / work`, `backups / import`).
    pub fn crumb(&self) -> String {
        let Some(o) = self.open() else { return String::new() };
        match o.section {
            Section::Passwords => {
                if o.pw.draft.as_ref().is_some_and(|d| d.is_new) {
                    "passwords / new".into()
                } else if o.pw.draft.is_some() {
                    "passwords / edit".into()
                } else if let Some(f) = &o.pw.folder {
                    format!("passwords / {f}")
                } else if let Some(t) = &o.pw.tag {
                    format!("passwords / #{t}")
                } else {
                    "passwords".into()
                }
            }
            Section::SshHosts => {
                if o.hosts.draft.as_ref().is_some_and(|d| d.is_new) {
                    "ssh hosts / new".into()
                } else if o.hosts.draft.is_some() {
                    "ssh hosts / edit".into()
                } else if let Some(t) = &o.hosts.tag {
                    format!("ssh hosts / #{t}")
                } else {
                    "ssh hosts".into()
                }
            }
            Section::Backups if o.backups.import.is_some() => "backups / import".into(),
            s => s.slug().to_owned(),
        }
    }

    /// Read the vault file's KDF memory cost in MiB for the lock screen hint.
    pub fn vault_kdf_mib(&self) -> u32 {
        std::fs::read(self.file.path())
            .ok()
            .and_then(|b| (b.len() >= 12).then(|| u32::from_le_bytes([b[8], b[9], b[10], b[11]]) / 1024))
            .filter(|&m| m > 0)
            .unwrap_or(64)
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
        match self.file.unlock_with_key(&raw) {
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
                false
            }
        }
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
        std::thread::spawn(move || {
            let _ = tx.send(biometric::verify());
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
        let busy = match &mut self.phase {
            Phase::Locked(form) => {
                if let Some(rx) = &form.bio {
                    match rx.try_recv() {
                        Ok(biometric::Outcome::Verified) => {
                            form.bio = None;
                            bio_ok = true;
                        }
                        Ok(biometric::Outcome::Cancelled) | Err(mpsc::TryRecvError::Disconnected) => form.bio = None,
                        Ok(biometric::Outcome::Failed(msg)) => {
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
        if bio_ok
            && !self.unlock_with_keychain(now)
            && let Phase::Locked(form) = &mut self.phase
        {
            form.error = Some("The keychain entry is missing or out of date. Use your master password.".into());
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
        if self.settings.remember_device && !self.demo && keychain::load(self.file.path()).is_none() {
            let _ = keychain::store(self.file.path(), &session.key().to_raw());
        }
        let selected = vault.entries.iter().find(|e| e.favorite).or(vault.entries.first()).map(|e| e.id);
        self.phase = Phase::Open(Box::new(Open {
            vault,
            session,
            section: self.open_at.take().unwrap_or(Section::Passwords),
            pw: PasswordsView { selected, ..PasswordsView::default() },
            keys: KeysView::default(),
            hosts: HostsView { auto_write: std::mem::take(&mut self.auto_write), ..HostsView::default() },
            backups: BackupsView::default(),
            prefs: SettingsView::default(),
            lights: Lights::default(),
            ssh_dir: self.paths.ssh.clone(),
            // When the file was last written, not "now".
            saved_at: std::fs::metadata(self.file.path())
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or_else(now_ms),
            save_error: None,
        }));
        self.ward = Ward::Rest;
        self.activity.set(Instant::now());
    }

    /// Locks: drops the decrypted vault and the key (both zeroize on drop)
    /// and clears the clipboard if it still holds a secret we copied.
    pub fn lock(&mut self) {
        if !self.is_open() {
            return;
        }
        self.clip.clear_if_ours();
        self.palette = false;
        self.generator.open = false;
        self.pick = None;
        self.picked = None;
        self.phase = Phase::Locked(UnlockForm::default());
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
