//! The browsers Wardlight knows, and what each needs: a *manifest* that says
//! which program to start for our extension, and the extension itself.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::json;

/// What browsers call the helper.
pub const HELPER: &str = "dev.wardlight.browser";
/// Follows from the `key` in `extension/chromium.json`, wherever it's loaded from.
pub const CHROMIUM_ID: &str = "fbbnobbbhjmfgdiojggplijlplibdmpe";
pub const GECKO_ID: &str = "autofill@wardlight.dev";
/// The helper's socket, when it isn't the usual one (`--demo`).
pub const SOCKET_FLAG: &str = "--browser-socket";
const TEMPLATE_VERSION: &str = "@VERSION@";

/// The extension's version: Wardlight's, and a number that changes with the
/// extension's files, so a browser running an older copy is noticed.
pub fn version() -> &'static str {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| {
        let mut h = crc32fast::Hasher::new();
        for gecko in [false, true] {
            for (_, b) in files(gecko, TEMPLATE_VERSION) {
                h.update(&b);
            }
        }
        format!("{}.{}", env!("CARGO_PKG_VERSION"), h.finalize() % 65_535)
    })
}

const CHROMIUM_FOLDER: &str = "Wardlight extension";
const GECKO_FILE: &str = "Wardlight.xpi";

/// Which extension format a browser uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Chromium,
    Firefox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Browser {
    Ardia,
    Chrome,
    Helium,
    Dia,
    Arc,
    Brave,
    Edge,
    Vivaldi,
    Zen,
    FirefoxDev,
    FirefoxNightly,
}

impl Browser {
    pub const ALL: [Browser; 11] = [
        Browser::Ardia,
        Browser::Chrome,
        Browser::Helium,
        Browser::Dia,
        Browser::Arc,
        Browser::Brave,
        Browser::Edge,
        Browser::Vivaldi,
        Browser::Zen,
        Browser::FirefoxDev,
        Browser::FirefoxNightly,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Browser::Ardia => "Ardia",
            Browser::Chrome => "Chrome",
            Browser::Helium => "Helium",
            Browser::Dia => "Dia",
            Browser::Arc => "Arc",
            Browser::Brave => "Brave",
            Browser::Edge => "Edge",
            Browser::Vivaldi => "Vivaldi",
            Browser::Zen => "Zen",
            Browser::FirefoxDev => "Firefox Developer Edition",
            Browser::FirefoxNightly => "Firefox Nightly",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Browser::Zen | Browser::FirefoxDev | Browser::FirefoxNightly => Family::Firefox,
            _ => Family::Chromium,
        }
    }

    pub fn is_firefox(self) -> bool {
        self.family() == Family::Firefox
    }

    /// The bundle id and the team that signs it.
    pub fn signer(self) -> (&'static str, &'static str) {
        match self {
            Browser::Ardia => ("com.ardia.browser", "U5L5T3NGVV"),
            Browser::Chrome => ("com.google.Chrome", "EQHXZ8M8AV"),
            Browser::Helium => ("net.imput.helium", "S4Q33XPHB4"),
            Browser::Dia => ("company.thebrowser.dia", "S6N382Y83G"),
            Browser::Arc => ("company.thebrowser.Browser", "S6N382Y83G"),
            Browser::Brave => ("com.brave.Browser", "KL8N8XSYF4"),
            Browser::Edge => ("com.microsoft.edgemac", "UBF8T346G9"),
            Browser::Vivaldi => ("com.vivaldi.Vivaldi", "4XF3XNRN5Y"),
            Browser::Zen => ("app.zen-browser.zen", "9V5K9TP787"),
            Browser::FirefoxDev => ("org.mozilla.firefoxdeveloperedition", "43AQ936H96"),
            Browser::FirefoxNightly => ("org.mozilla.nightly", "43AQ936H96"),
        }
    }

    fn is_gecko(self) -> bool {
        self.is_firefox()
    }

    pub fn installed(self) -> bool {
        let app = match self {
            Browser::Ardia => "Ardia.app",
            Browser::Chrome => "Google Chrome.app",
            Browser::Helium => "Helium.app",
            Browser::Dia => "Dia.app",
            Browser::Arc => "Arc.app",
            Browser::Brave => "Brave Browser.app",
            Browser::Edge => "Microsoft Edge.app",
            Browser::Vivaldi => "Vivaldi.app",
            Browser::Zen => "Zen.app",
            Browser::FirefoxDev => "Firefox Developer Edition.app",
            Browser::FirefoxNightly => "Firefox Nightly.app",
        };
        let own = wardlight_ssh::config::home().map(|h| h.join("Applications").join(app));
        cfg!(target_os = "macos") && (Path::new("/Applications").join(app).exists() || own.is_some_and(|p| p.exists()))
    }

    /// Where the browser looks for manifests, under the home folder.
    fn manifests(self, home: &Path) -> PathBuf {
        home.join("Library/Application Support").join(match self {
            Browser::Ardia => "com.ardia.browser/Chromium/NativeMessagingHosts",
            Browser::Chrome => "Google/Chrome/NativeMessagingHosts",
            Browser::Helium => "net.imput.helium/NativeMessagingHosts",
            Browser::Dia => "Dia/User Data/NativeMessagingHosts",
            Browser::Arc => "Arc/User Data/NativeMessagingHosts",
            Browser::Brave => "BraveSoftware/Brave-Browser/NativeMessagingHosts",
            Browser::Edge => "Microsoft Edge/NativeMessagingHosts",
            Browser::Vivaldi => "Vivaldi/NativeMessagingHosts",
            Browser::Zen | Browser::FirefoxDev | Browser::FirefoxNightly => "Mozilla/NativeMessagingHosts",
        })
    }

    fn manifest(self, home: &Path) -> PathBuf {
        self.manifests(home).join(format!("{HELPER}.json"))
    }

    /// Was the browser pointed at Wardlight?
    pub fn is_set_up(self, home: &Path) -> bool {
        self.manifest(home).exists()
    }

    /// Points the browser at this Wardlight. Returns what to install: a
    /// folder, or a file for Zen.
    pub fn set_up(self, home: &Path, data: &Path, exe: &Path) -> io::Result<PathBuf> {
        let file = self.manifest(home);
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&file, manifest(self, exe))?;
        self.write_extension(data)
    }

    /// The person turned it off. The extension stays until they remove it,
    /// with nobody to talk to.
    pub fn take_down(self, home: &Path) -> io::Result<()> {
        match std::fs::remove_file(self.manifest(home)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Wardlight moved or was updated: same browsers, new paths and files.
    pub fn refresh(self, home: &Path, data: &Path, exe: &Path) -> io::Result<()> {
        if !self.is_set_up(home) {
            return Ok(());
        }
        let want = manifest(self, exe);
        if std::fs::read(self.manifest(home)).is_ok_and(|now| now == want.as_bytes()) && self.extension(data).exists() && !self.is_old(data) {
            return Ok(());
        }
        self.set_up(home, data, exe).map(drop)
    }

    /// What to install, once it's written.
    pub fn extension(self, data: &Path) -> PathBuf {
        data.join("browser").join(if self.is_gecko() { GECKO_FILE } else { CHROMIUM_FOLDER })
    }

    fn is_old(self, data: &Path) -> bool {
        std::fs::read_to_string(data.join("browser").join("version")).is_ok_and(|v| v != version())
    }

    fn write_extension(self, data: &Path) -> io::Result<PathBuf> {
        let dir = data.join("browser");
        std::fs::create_dir_all(&dir)?;
        // Both, so one stamp covers them.
        let folder = dir.join(CHROMIUM_FOLDER);
        std::fs::create_dir_all(&folder)?;
        for (name, bytes) in files(false, version()) {
            std::fs::write(folder.join(name), bytes)?;
        }
        std::fs::write(dir.join(GECKO_FILE), zip(&files(true, version())))?;
        std::fs::write(dir.join("version"), version())?;
        Ok(self.extension(data))
    }
}

fn manifest(b: Browser, exe: &Path) -> String {
    let mut m = json!({ "name": HELPER, "description": "Wardlight", "path": exe, "type": "stdio" });
    if b.is_gecko() {
        m["allowed_extensions"] = json!([GECKO_ID]);
    } else {
        m["allowed_origins"] = json!([format!("chrome-extension://{CHROMIUM_ID}/")]);
    }
    serde_json::to_string_pretty(&m).unwrap_or_default()
}

fn files(gecko: bool, version: &str) -> Vec<(&'static str, Vec<u8>)> {
    let m = if gecko { include_str!("../extension/gecko.json") } else { include_str!("../extension/chromium.json") };
    vec![
        ("manifest.json", m.replace(TEMPLATE_VERSION, version).into_bytes()),
        ("background.js", include_bytes!("../extension/background.js").to_vec()),
        ("page.js", include_bytes!("../extension/page.js").to_vec()),
        ("icon-48.png", include_bytes!("../extension/icon-48.png").to_vec()),
        ("icon-128.png", include_bytes!("../extension/icon-128.png").to_vec()),
    ]
}

/// A zip with everything stored as it is, which is all an .xpi has to be.
fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut index) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let at = out.len() as u32;
        let mut head = Vec::new();
        // Version 1.0, no flags, stored, 1980-01-01 00:00.
        for v in [10u16, 0, 0, 0, 0x21] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc32fast::hash(data), data.len() as u32, data.len() as u32] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        head.extend_from_slice(&(name.len() as u16).to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&head);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        index.extend_from_slice(b"PK\x01\x02");
        index.extend_from_slice(&10u16.to_le_bytes());
        index.extend_from_slice(&head);
        // Comment, disk, and both kinds of attributes: nothing.
        index.extend_from_slice(&[0; 10]);
        index.extend_from_slice(&at.to_le_bytes());
        index.extend_from_slice(name.as_bytes());
    }
    let (at, n) = (out.len() as u32, files.len() as u16);
    out.extend_from_slice(&index);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&(index.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

/// The command line without `--browser-socket <path>` in front, and the path.
fn split(args: &[String]) -> (Option<&str>, &[String]) {
    match args {
        [flag, path, rest @ ..] if flag == SOCKET_FLAG => (Some(path), rest),
        _ => (None, args),
    }
}

/// Was Wardlight started by a browser, for our extension? Chrome and its kin
/// say which extension is asking; Firefox and its kin give the manifest and
/// then the extension.
pub fn is_helper(args: &[String]) -> bool {
    match split(args).1 {
        [origin, ..] if origin.starts_with("chrome-extension://") => origin.trim_end_matches('/') == format!("chrome-extension://{CHROMIUM_ID}"),
        [manifest, id, ..] => manifest.ends_with(&format!("{HELPER}.json")) && id == GECKO_ID,
        _ => false,
    }
}

/// The socket a helper was told to use, if any.
pub fn helper_socket(args: &[String]) -> Option<PathBuf> {
    split(args).0.map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn knows_when_a_browser_started_it() {
        let ours = format!("chrome-extension://{CHROMIUM_ID}/");
        for yes in [
            &[ours.as_str()][..],
            &[&ours, "--parent-window=0"],
            &["/Users/x/NativeMessagingHosts/dev.wardlight.browser.json", GECKO_ID],
            &["--browser-socket", "/tmp/s", &ours],
        ] {
            assert!(is_helper(&args(yes)), "{yes:?}");
        }
        for no in [
            &[][..],
            &["--demo"],
            &["import", "passwords.csv"],
            &["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"],
            &["/x/dev.wardlight.browser.json", "other@addon"],
            &["--browser-socket", "/tmp/s"],
        ] {
            assert!(!is_helper(&args(no)), "{no:?}");
        }
        assert_eq!(helper_socket(&args(&["--browser-socket", "/tmp/s", &ours])), Some("/tmp/s".into()));
        assert_eq!(helper_socket(&args(&[&ours])), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_id_follows_from_the_key() {
        use std::process::{Command, Stdio};
        let m: serde_json::Value = serde_json::from_str(include_str!("../extension/chromium.json")).unwrap();
        // sha256 of the key, its first 32 hex digits written as a..p.
        let key = m["key"].as_str().unwrap();
        let mut sh = Command::new("sh").args(["-c", "base64 -d | shasum -a 256"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut sh.stdin.take().unwrap(), key.as_bytes()).unwrap();
        let out = String::from_utf8(sh.wait_with_output().unwrap().stdout).unwrap();
        let id: String = out[..32].chars().map(|c| (b'a' + c.to_digit(16).unwrap() as u8) as char).collect();
        assert_eq!(id, CHROMIUM_ID);
    }

    #[test]
    fn sets_up_refreshes_and_takes_down() {
        let d = tempfile::tempdir().unwrap();
        let (home, data) = (d.path().join("home"), d.path().join("data"));
        for b in Browser::ALL {
            assert!(!b.is_set_up(&home));
            b.refresh(&home, &data, Path::new("/new")).unwrap();
            assert!(!b.is_set_up(&home), "refreshing never sets up");
            let ext = b.set_up(&home, &data, Path::new("/Applications/W.app/w")).unwrap();
            assert!(b.is_set_up(&home) && ext.exists());
            b.refresh(&home, &data, Path::new("/moved/w")).unwrap();
            let m: serde_json::Value = serde_json::from_slice(&std::fs::read(b.manifest(&home)).unwrap()).unwrap();
            assert_eq!((m["name"].as_str(), m["path"].as_str(), m["type"].as_str()), (Some(HELPER), Some("/moved/w"), Some("stdio")));
            // Ardia only keeps hosts whose name and path pass these.
            assert!(HELPER.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'.'));
            b.take_down(&home).unwrap();
            b.take_down(&home).unwrap();
            assert!(!b.is_set_up(&home));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_xpi_opens() {
        let d = tempfile::tempdir().unwrap();
        let ext = Browser::Zen.set_up(&d.path().join("h"), d.path(), Path::new("/w")).unwrap();
        let out = std::process::Command::new("unzip").args(["-t", "-q"]).arg(&ext).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let out = std::process::Command::new("unzip").arg("-p").arg(&ext).arg("manifest.json").output().unwrap();
        let m: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(m["version"], version());
        // What browsers accept: up to four numbers, none over 65535.
        assert!(version().split('.').count() == 4 && version().split('.').all(|n| n.parse::<u16>().is_ok()));
    }
}
