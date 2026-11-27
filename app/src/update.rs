//! Updates from GitHub releases.
//!
//! Wardlight asks `api.github.com` for the latest release of
//! amiralibg/wardlight (shortly after launch, then every six hours; turn it
//! off with `check_updates: false` in settings.json). Nothing else is sent.
//!
//! On macOS, "install" downloads the release's .dmg, checks its SHA-256
//! against the release's SHA256SUMS.txt, verifies the app's code signature,
//! swaps it in place of the running Wardlight.app and relaunches. Elsewhere
//! it opens the release page.
//!
//! Downloads use the system `curl` (macOS, Windows 10+ and Linux all ship
//! it), so there's no TLS stack in the binary for this.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const REPO: &str = "amiralibg/wardlight";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(6 * 3600);
const FIRST_AFTER: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    /// The download for this platform, and its checksum list.
    pub asset: Option<(String, String)>,
    pub sums: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing(Release),
    /// Installed at this path; the shell relaunches it.
    Ready(PathBuf),
    Failed(String),
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Installed(Result<PathBuf, String>),
}

pub struct Updater {
    pub status: Status,
    /// The update dialog is open.
    pub dialog: bool,
    rx: Option<mpsc::Receiver<Msg>>,
    started: Instant,
    last_check: Option<Instant>,
    /// The user asked (menu or palette): show the answer even if up to date.
    manual: bool,
}

impl Updater {
    pub fn new() -> Self {
        Self { status: Status::Idle, dialog: false, rx: None, started: Instant::now(), last_check: None, manual: false }
    }

    /// Does [`tick`](Self::tick) have anything to do? (Read-only, so the
    /// shell can skip waking the view.)
    pub fn wants_tick(&self, auto: bool) -> bool {
        let due = match self.last_check {
            None => self.started.elapsed() > FIRST_AFTER,
            Some(t) => t.elapsed() > EVERY,
        };
        self.rx.is_some() || (auto && due && matches!(self.status, Status::Idle | Status::UpToDate | Status::Failed(_)))
    }

    /// Checks now (from the menu or palette) and opens the dialog with the answer.
    pub fn check_now(&mut self) {
        self.manual = true;
        self.dialog = true;
        self.start_check();
    }

    fn start_check(&mut self) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Checked(check()));
        });
        self.rx = Some(rx);
        self.last_check = Some(Instant::now());
        self.status = Status::Checking;
    }

    pub fn install(&mut self) {
        let Status::Available(rel) = &self.status else { return };
        if self.rx.is_some() {
            return;
        }
        let rel = rel.clone();
        self.status = Status::Installing(rel.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = running_bundle().ok_or_else(|| "Wardlight isn't running from an app bundle, so it can't replace itself".to_owned());
            let _ = tx.send(Msg::Installed(res.and_then(|b| install(&rel, &b))));
        });
        self.rx = Some(rx);
    }

    /// Once a second from the shell. Returns true when something changed.
    pub fn tick(&mut self, auto: bool) -> bool {
        let due = match self.last_check {
            None => self.started.elapsed() > FIRST_AFTER,
            Some(t) => t.elapsed() > EVERY,
        };
        let mut changed = false;
        if auto && due && self.rx.is_none() && matches!(self.status, Status::Idle | Status::UpToDate | Status::Failed(_)) {
            self.start_check();
            changed = self.manual;
        }
        let Some(rx) = &self.rx else { return changed };
        let msg = match rx.try_recv() {
            Ok(m) => m,
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                self.status = Status::Failed("the update check stopped unexpectedly".into());
                return true;
            }
        };
        self.rx = None;
        match msg {
            Msg::Checked(Ok(Some(rel))) => self.status = Status::Available(rel),
            Msg::Checked(Ok(None)) => self.status = Status::UpToDate,
            Msg::Checked(Err(e)) => {
                // Automatic checks fail quietly (offline is normal).
                self.status = if self.manual { Status::Failed(e) } else { Status::Idle };
            }
            Msg::Installed(Ok(path)) => self.status = Status::Ready(path),
            Msg::Installed(Err(e)) => self.status = Status::Failed(e),
        }
        self.manual = false;
        true
    }
}

/// `1.2.3` → (1, 2, 3); pre-release suffixes are ignored.
fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn asset_suffix() -> &'static str {
    if cfg!(target_os = "macos") {
        "-macos.dmg"
    } else if cfg!(target_os = "windows") {
        "-windows-x64.zip"
    } else {
        "-linux-x86_64.tar.gz"
    }
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--tlsv1.2", "--max-time", "300", "-H", "User-Agent: wardlight-updater"])
        .args(args)
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("download failed: {}", err.trim()));
    }
    Ok(out.stdout)
}

/// Parses the GitHub "latest release" response.
fn parse_release(json: &[u8]) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("unexpected reply from GitHub: {e}"))?;
    let tag = v["tag_name"].as_str().ok_or("the release has no tag")?;
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let find = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            pred(name).then(|| (name.to_owned(), url.to_owned()))
        })
    };
    let suffix = asset_suffix();
    Ok(Release {
        version: tag.trim_start_matches('v').to_owned(),
        notes: v["body"].as_str().unwrap_or("").trim().to_owned(),
        page: v["html_url"].as_str().unwrap_or("").to_owned(),
        asset: find(&|n| n.ends_with(suffix)),
        sums: find(&|n| n == "SHA256SUMS.txt").map(|(_, url)| url),
    })
}

/// Asks GitHub for the latest release. `None` when we're up to date.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = curl(&["--max-time", "20", "-H", "Accept: application/vnd.github+json", &url])?;
    let rel = parse_release(&body)?;
    Ok(is_newer(&rel.version, CURRENT).then_some(rel))
}

/// The `.app` bundle this binary runs from, if any.
pub fn running_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

/// Can this copy replace itself? (A macOS app bundle in a folder we can write.)
pub fn can_self_install() -> bool {
    cfg!(target_os = "macos") && running_bundle().is_some_and(|b| b.parent().is_some_and(writable))
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".wardlight-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The expected hash for `name` in a `sha256sum` listing.
fn expected_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| hash.trim().to_lowercase())
    })
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("couldn't run {cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Downloads, verifies and swaps the new app in for `bundle`. Returns the bundle path.
pub fn install(rel: &Release, bundle: &Path) -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("updating in place only works on macOS for now; download it from the release page".into());
    }
    let bundle = bundle.to_path_buf();
    let parent = bundle.parent().ok_or("the app has no parent folder")?.to_path_buf();
    if !writable(&parent) {
        return Err(format!("{} isn't writable; download the update from the release page instead", parent.display()));
    }
    let (name, url) = rel.asset.clone().ok_or("the release has no macOS download")?;
    let sums_url = rel.sums.clone().ok_or("the release has no SHA256SUMS.txt to check the download against")?;

    let work = std::env::temp_dir().join(format!("wardlight-update-{}-{}", rel.version, std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| {
        let dmg_bytes = curl(&[&url])?;
        let sums = String::from_utf8(curl(&[&sums_url])?).map_err(|_| "SHA256SUMS.txt isn't text")?;
        let want = expected_sum(&sums, &name).ok_or_else(|| format!("{name} isn't listed in SHA256SUMS.txt"))?;
        if sha256_hex(&dmg_bytes) != want {
            return Err("the download doesn't match its published SHA-256; not installing it".to_owned());
        }
        let dmg = work.join(&name);
        std::fs::write(&dmg, &dmg_bytes).map_err(|e| e.to_string())?;
        let mnt = work.join("mnt");
        std::fs::create_dir_all(&mnt).map_err(|e| e.to_string())?;
        let (dmg_s, mnt_s) = (dmg.to_string_lossy().into_owned(), mnt.to_string_lossy().into_owned());
        run("hdiutil", &["attach", "-nobrowse", "-readonly", "-quiet", "-mountpoint", &mnt_s, &dmg_s])?;
        let staged = parent.join(".Wardlight-update.app");
        let copied = (|| {
            let new_app = mnt.join("Wardlight.app");
            if !new_app.exists() {
                return Err("the disk image has no Wardlight.app".to_owned());
            }
            let _ = std::fs::remove_dir_all(&staged);
            run("ditto", &[&new_app.to_string_lossy(), &staged.to_string_lossy()])?;
            Ok(())
        })();
        let _ = run("hdiutil", &["detach", "-quiet", &mnt_s]);
        copied?;
        let staged_s = staged.to_string_lossy().into_owned();
        if let Err(e) = run("codesign", &["--verify", "--deep", &staged_s]) {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(format!("the new app's signature doesn't verify ({e}); not installing it"));
        }
        let plist = staged.join("Contents/Info.plist");
        let got = run("plutil", &["-extract", "CFBundleShortVersionString", "raw", &plist.to_string_lossy()]).unwrap_or_default();
        if got.trim() != rel.version {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(format!("the download says it's version {}, not {}; not installing it", got.trim(), rel.version));
        }
        // Swap: old aside, new in, old gone. Renames on one volume are atomic.
        let old = parent.join(".Wardlight-old.app");
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&bundle, &old).map_err(|e| format!("couldn't move the old app aside: {e}"))?;
        if let Err(e) = std::fs::rename(&staged, &bundle) {
            let _ = std::fs::rename(&old, &bundle);
            return Err(format!("couldn't put the new app in place: {e}"));
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(bundle.clone())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Starts the new copy a moment after this one exits.
pub fn relaunch(bundle: &Path) {
    let quoted = format!("'{}'", bundle.to_string_lossy().replace('\'', r"'\''"));
    let _ = Command::new("sh").arg("-c").arg(format!("sleep 1; open {quoted}")).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.0.2", "0.0.1"));
        assert!(is_newer("v0.1.0", "0.0.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.0.1", "0.0.1"));
        assert!(!is_newer("0.0.1", "0.0.2"));
        assert!(!is_newer("0.0.2-beta", "0.0.2"));
        assert!(!is_newer("nonsense", "0.0.1"));
    }

    #[test]
    fn release_json() {
        let json = br#"{"tag_name":"v0.0.2","body":"Fixes","html_url":"https://github.com/amiralibg/wardlight/releases/tag/v0.0.2",
          "assets":[{"name":"Wardlight-0.0.2-macos.dmg","browser_download_url":"https://x/m.dmg"},
                    {"name":"Wardlight-0.0.2-windows-x64.zip","browser_download_url":"https://x/w.zip"},
                    {"name":"wardlight-0.0.2-linux-x86_64.tar.gz","browser_download_url":"https://x/l.tgz"},
                    {"name":"SHA256SUMS.txt","browser_download_url":"https://x/sums"}]}"#;
        let r = parse_release(json).unwrap();
        assert_eq!(r.version, "0.0.2");
        assert_eq!(r.notes, "Fixes");
        assert_eq!(r.sums.as_deref(), Some("https://x/sums"));
        let (name, _) = r.asset.unwrap();
        assert!(name.ends_with(asset_suffix()));
    }

    /// The whole install against the real latest release, into a throwaway
    /// copy of dist/Wardlight.app. Network; run with
    /// `cargo test -p wardlight -- --ignored live_install`.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn live_install() {
        let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
        let rel = parse_release(&curl(&[&url]).unwrap()).unwrap();
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist/Wardlight.app");
        assert!(dist.exists(), "run scripts/bundle-macos.sh first");
        let dir = std::env::temp_dir().join(format!("wardlight-live-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bundle = dir.join("Wardlight.app");
        run("ditto", &[&dist.to_string_lossy(), &bundle.to_string_lossy()]).unwrap();
        let got = install(&rel, &bundle).unwrap();
        let plist = got.join("Contents/Info.plist");
        let v = run("plutil", &["-extract", "CFBundleShortVersionString", "raw", &plist.to_string_lossy()]).unwrap();
        assert_eq!(v.trim(), rel.version);
        assert!(!dir.join(".Wardlight-old.app").exists() && !dir.join(".Wardlight-update.app").exists());
        run("codesign", &["--verify", "--deep", &got.to_string_lossy()]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checksums() {
        let sums = "abc123  Wardlight-0.0.2-macos.dmg\nDEF456 *wardlight-0.0.2-linux-x86_64.tar.gz\n";
        assert_eq!(expected_sum(sums, "Wardlight-0.0.2-macos.dmg").as_deref(), Some("abc123"));
        assert_eq!(expected_sum(sums, "wardlight-0.0.2-linux-x86_64.tar.gz").as_deref(), Some("def456"));
        assert_eq!(expected_sum(sums, "other"), None);
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
