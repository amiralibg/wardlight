//! Where files live and the non-secret settings (read before unlock, so
//! they're stored in plain JSON next to the vault).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct Paths {
    pub vault: PathBuf,
    pub settings: PathBuf,
    /// Default folder for scheduled backups (used by the Backups screen, next).
    #[allow(dead_code)]
    pub backups: PathBuf,
    /// The SSH directory: `~/.ssh`, or a scratch folder for `--demo` so the
    /// demo never touches your real config or keys.
    pub ssh: PathBuf,
    /// Where browsers' helpers reach the app.
    pub browsers: PathBuf,
    /// The home folder browsers keep their files in; a pretend one for
    /// `--demo`.
    pub home: PathBuf,
}

impl Paths {
    pub fn platform() -> Self {
        let dirs = directories::ProjectDirs::from("dev", "wardlight", "Wardlight");
        let data = dirs.as_ref().map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from(".wardlight"));
        let config = dirs.as_ref().map(|d| d.config_dir().to_path_buf()).unwrap_or_else(|| data.clone());
        let docs = directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf)).unwrap_or_else(|| data.clone());
        let ssh = wardlight_ssh::config::home().map(|h| h.join(".ssh")).unwrap_or_else(|| data.join("ssh"));
        Self { vault: data.join("vault.ward"), settings: config.join("settings.json"), backups: docs.join("Wardlight Backups"), ssh, browsers: data.join("browser.sock"), home: wardlight_ssh::config::home().unwrap_or(data) }
    }

    /// Everything inside `dir` (used by `--demo` and tests).
    pub fn in_dir(dir: &Path) -> Self {
        Self { vault: dir.join("vault.ward"), settings: dir.join("settings.json"), backups: dir.join("backups"), ssh: dir.join("ssh"), browsers: dir.join("browser.sock"), home: dir.join("home") }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookPref {
    #[default]
    Native,
    Lumen,
    Mac,
    Windows,
    Gnome,
}

/// Which terminal "Connect" opens (macOS; elsewhere it's always automatic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalPref {
    #[default]
    Auto,
    Ghostty,
    ITerm,
    Apple,
}

impl TerminalPref {
    pub fn terminal(self) -> wardlight_ssh::launch::Terminal {
        use wardlight_ssh::launch::Terminal;
        match self {
            TerminalPref::Auto => Terminal::Auto,
            TerminalPref::Ghostty => Terminal::Ghostty,
            TerminalPref::ITerm => Terminal::ITerm,
            TerminalPref::Apple => Terminal::Apple,
        }
    }
}

/// The shortcut that opens quick access over any app (macOS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuickKey {
    #[default]
    ShiftCmdSpace,
    OptSpace,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentPref {
    /// The light in the keyhole.
    #[default]
    Ward,
    Blue,
    Violet,
    Green,
    Amber,
    Rose,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSchedule {
    pub enabled: bool,
    pub dir: Option<PathBuf>,
    pub every_hours: u32,
    pub keep: u32,
    /// Unix ms of the last scheduled backup.
    pub last: Option<i64>,
}

impl Default for BackupSchedule {
    fn default() -> Self {
        Self { enabled: false, dir: None, every_hours: 24, keep: 10, last: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowGeom {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePref,
    pub look: LookPref,
    pub accent: AccentPref,
    /// See-through, blurred window background (sidebar, lists, title bar);
    /// detail panels stay opaque.
    pub translucent: bool,
    /// Minutes of inactivity before locking; 0 = never.
    pub auto_lock_min: u32,
    pub lock_on_sleep: bool,
    /// Seconds before a copied secret is cleared from the clipboard; 0 = never.
    pub clipboard_clear_s: u32,
    /// Show single-key hints (`C copy`) next to actions.
    pub key_hints: bool,
    /// The vault key is kept in the OS keychain.
    pub remember_device: bool,
    /// Touch ID / Windows Hello / fprintd before the keychain key is used.
    pub biometric: bool,
    /// Serve the vault's SSH keys to `ssh` through an agent.
    pub ssh_agent: bool,
    pub terminal: TerminalPref,
    pub quick_key: QuickKey,
    /// Servers opens on the map rather than the list.
    pub server_map: bool,
    pub backup: BackupSchedule,
    /// Ask GitHub for new releases (shortly after launch, then every 6 h).
    pub check_updates: bool,
    /// Remembered window position and size.
    pub window: Option<WindowGeom>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            look: LookPref::Native,
            accent: AccentPref::Ward,
            translucent: false,
            auto_lock_min: 10,
            lock_on_sleep: true,
            clipboard_clear_s: 30,
            key_hints: true,
            remember_device: false,
            biometric: false,
            ssh_agent: true,
            terminal: TerminalPref::Auto,
            quick_key: QuickKey::ShiftCmdSpace,
            server_map: true,
            backup: BackupSchedule::default(),
            check_updates: true,
            window: None,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        wardlight_vault::store::write_atomic(path, &bytes).map_err(|e| std::io::Error::other(e.to_string()))
    }
}
