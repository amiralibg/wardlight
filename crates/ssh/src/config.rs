//! `~/.ssh/config`: read hosts from it, and write Wardlight's hosts into a
//! managed block that never touches anything else in the file.
//!
//! ```text
//! Host github.com          ← yours, untouched
//!     User git
//!
//! # BEGIN wardlight (managed by Wardlight; edits inside are replaced)
//! Host prod-api
//!     HostName 10.20.0.14
//!     ...
//! # END wardlight
//!
//! Host *                   ← yours, untouched
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use wardlight_vault::SshHost;

use crate::{Error, Result};

pub const BEGIN: &str = "# BEGIN wardlight";
pub const END: &str = "# END wardlight";
const BEGIN_LINE: &str = "# BEGIN wardlight (managed by Wardlight; edits inside are replaced)";

/// The default config location: `~/.ssh/config`.
pub fn default_path() -> Option<PathBuf> {
    home().map(|h| h.join(".ssh").join("config"))
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// One `Host` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSection {
    pub patterns: Vec<String>,
    /// Options as written (keyword, value), in order.
    pub options: Vec<(String, String)>,
    /// Inside Wardlight's managed block.
    pub managed: bool,
}

fn split_kv(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (k, v) = match line.find(|c: char| c.is_whitespace() || c == '=') {
        Some(i) => (&line[..i], line[i..].trim_start_matches(|c: char| c.is_whitespace() || c == '=').trim()),
        None => (line, ""),
    };
    Some((k.to_owned(), v.trim_matches('"').to_owned()))
}

/// Parses `Host` sections. `Match` sections and top-level options are skipped.
pub fn parse(text: &str) -> Vec<HostSection> {
    let mut out: Vec<HostSection> = Vec::new();
    let mut in_match = false;
    let mut managed = false;
    for raw in text.lines() {
        let t = raw.trim();
        if t.starts_with(BEGIN) {
            managed = true;
            continue;
        }
        if t.starts_with(END) {
            managed = false;
            continue;
        }
        let Some((k, v)) = split_kv(raw) else { continue };
        if k.eq_ignore_ascii_case("host") {
            in_match = false;
            out.push(HostSection { patterns: v.split_whitespace().map(str::to_owned).collect(), options: Vec::new(), managed });
        } else if k.eq_ignore_ascii_case("match") {
            in_match = true;
        } else if !in_match && let Some(h) = out.last_mut() {
            h.options.push((k, v));
        }
    }
    out
}

fn is_concrete(pattern: &str) -> bool {
    !pattern.contains(['*', '?', '!'])
}

/// Hosts worth importing: one per concrete alias outside Wardlight's block
/// (wildcard sections like `Host *` are defaults, not hosts).
pub fn import_hosts(text: &str) -> Vec<SshHost> {
    let mut hosts = Vec::new();
    for sec in parse(text).into_iter().filter(|s| !s.managed) {
        for alias in sec.patterns.iter().filter(|p| is_concrete(p)) {
            let mut h = SshHost { alias: alias.clone(), ..SshHost::default() };
            for (k, v) in &sec.options {
                match k.to_ascii_lowercase().as_str() {
                    "hostname" => h.hostname = v.clone(),
                    "user" => h.user = v.clone(),
                    "port" => h.port = v.parse().unwrap_or(22),
                    "identityfile" => h.identity_file = Some(v.clone()),
                    "proxyjump" => h.jump_host = v.clone(),
                    _ => h.options.push((k.clone(), v.clone())),
                }
            }
            if h.hostname.is_empty() {
                h.hostname = alias.clone();
            }
            hosts.push(h);
        }
    }
    hosts
}

fn quote(v: &str) -> String {
    if v.contains(char::is_whitespace) { format!("\"{v}\"") } else { v.to_owned() }
}

/// How `ssh` gets at the vault key a host is linked to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// A private key file on disk.
    File(String),
    /// Wardlight's agent. `public` is the public key file that tells `ssh`
    /// which of the agent's keys to use, so a server never sees the others.
    Agent { socket: String, public: String },
}

/// Renders Wardlight's block. `identity(host)` says how `ssh` reaches the
/// host's linked vault key.
pub fn render_block(hosts: &[SshHost], identity: impl Fn(&SshHost) -> Option<Identity>) -> String {
    let mut s = String::new();
    s.push_str(BEGIN_LINE);
    s.push('\n');
    for h in hosts.iter().filter(|h| !h.alias.trim().is_empty()) {
        s.push_str(&format!("Host {}\n", h.alias.trim()));
        if !h.hostname.is_empty() && h.hostname != h.alias {
            s.push_str(&format!("    HostName {}\n", h.hostname));
        }
        if !h.user.is_empty() {
            s.push_str(&format!("    User {}\n", h.user));
        }
        if h.port != 22 && h.port != 0 {
            s.push_str(&format!("    Port {}\n", h.port));
        }
        if let Some(id) = identity(h).or_else(|| h.identity_file.clone().map(Identity::File)) {
            let file = match &id {
                Identity::File(f) => f,
                Identity::Agent { socket, public } => {
                    s.push_str(&format!("    IdentityAgent {}\n", quote(socket)));
                    public
                }
            };
            s.push_str(&format!("    IdentityFile {}\n", quote(file)));
            s.push_str("    IdentitiesOnly yes\n");
        }
        if !h.jump_host.is_empty() {
            s.push_str(&format!("    ProxyJump {}\n", h.jump_host));
        }
        for (k, v) in &h.options {
            s.push_str(&format!("    {k} {}\n", quote(v)));
        }
    }
    s.push_str(END);
    s.push('\n');
    s
}

/// Line range `[start, end]` (inclusive) of the managed block, if any.
fn block_range(lines: &[&str]) -> Result<Option<(usize, usize)>> {
    let begins: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with(BEGIN)).map(|(i, _)| i).collect();
    let ends: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with(END)).map(|(i, _)| i).collect();
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => Ok(None),
        ([b], [e]) if b < e => Ok(Some((*b, *e))),
        _ => Err(Error::BrokenBlock),
    }
}

/// Returns `existing` with Wardlight's block replaced by `block` (or
/// appended when there is none). Lines outside the block are kept exactly,
/// so applying the same block twice changes nothing.
pub fn apply_block(existing: &str, block: &str) -> Result<String> {
    let lines: Vec<&str> = existing.lines().collect();
    let trailing_newline = existing.ends_with('\n') || existing.is_empty();
    let block = block.trim_end_matches('\n');
    let mut out = match block_range(&lines)? {
        Some((b, e)) => {
            let mut v: Vec<String> = lines[..b].iter().map(|s| s.to_string()).collect();
            if !block.is_empty() {
                v.push(block.to_owned());
            }
            v.extend(lines[e + 1..].iter().map(|s| s.to_string()));
            v.join("\n")
        }
        None if block.is_empty() => existing.trim_end_matches('\n').to_owned(),
        None => {
            let body = existing.trim_end_matches('\n');
            if body.is_empty() { block.to_owned() } else { format!("{body}\n\n{block}") }
        }
    };
    if trailing_newline || !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// Removes Wardlight's block (and nothing else).
pub fn remove_block(existing: &str) -> Result<String> {
    apply_block(existing, "")
}

/// Reads a config file; a missing file is empty.
pub fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.into()),
    }
}

/// Writes the config: optionally copies the current file to
/// `config.wardlight.bak`, then replaces it atomically. New files are 0600;
/// existing ones keep their permissions.
pub fn write(path: &Path, text: &str, backup: bool) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = existing_mode(path);
    if backup && path.exists() {
        let mut b = path.as_os_str().to_owned();
        b.push(".wardlight.bak");
        fs::copy(path, PathBuf::from(b))?;
    }
    wardlight_vault::store::write_atomic(path, text.as_bytes()).map_err(|e| Error::Key(e.to_string()))?;
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(m))?;
    }
    let _ = mode;
    Ok(())
}

fn existing_mode(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// What writing `block` would change in `existing`'s managed block, by alias.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl Pending {
    pub fn total(&self) -> usize {
        self.added.len() + self.changed.len() + self.removed.len()
    }
}

/// Has Wardlight's block been written to this config?
pub fn has_block(existing: &str) -> bool {
    existing.lines().any(|l| l.trim_start().starts_with(BEGIN))
}

/// Compares the hosts in `existing`'s managed block with those in `block`.
pub fn pending(existing: &str, block: &str) -> Pending {
    let old: Vec<HostSection> = parse(existing).into_iter().filter(|s| s.managed).collect();
    let new: Vec<HostSection> = parse(block).into_iter().map(|mut s| {
        s.managed = true;
        s
    }).collect();
    let find = |v: &[HostSection], alias: &str| v.iter().find(|s| s.patterns.iter().any(|p| p == alias)).cloned();
    let mut p = Pending::default();
    for s in &new {
        for alias in &s.patterns {
            match find(&old, alias) {
                None => p.added.push(alias.clone()),
                Some(o) if o.options != s.options => p.changed.push(alias.clone()),
                Some(_) => {}
            }
        }
    }
    for s in &old {
        for alias in &s.patterns {
            if find(&new, alias).is_none() {
                p.removed.push(alias.clone());
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER_CONFIG: &str = "\
# my settings
Include ~/.orbstack/ssh/config

Host github.com
    User git
    IdentityFile ~/.ssh/id_ed25519

Host prod-api old-api
  HostName=10.20.0.14
  User root
  Port 2222
  ServerAliveInterval 30

Match host *.corp exec \"true\"
    User corp

Host *
    AddKeysToAgent yes
";

    fn host(alias: &str, hostname: &str) -> SshHost {
        SshHost { alias: alias.into(), hostname: hostname.into(), user: "deploy".into(), ..SshHost::default() }
    }

    #[test]
    fn parses_and_imports() {
        let hosts = import_hosts(USER_CONFIG);
        let aliases: Vec<&str> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, ["github.com", "prod-api", "old-api"]);
        let p = &hosts[1];
        assert_eq!((p.hostname.as_str(), p.user.as_str(), p.port), ("10.20.0.14", "root", 2222));
        assert_eq!(p.options, [("ServerAliveInterval".to_string(), "30".to_string())]);
        assert_eq!(hosts[0].identity_file.as_deref(), Some("~/.ssh/id_ed25519"));
        assert_eq!(hosts[0].hostname, "github.com");
    }

    #[test]
    fn appends_block_and_keeps_foreign_lines() {
        let block = render_block(&[host("prod-db", "10.20.0.31")], |_| None);
        let out = apply_block(USER_CONFIG, &block).unwrap();
        assert!(out.starts_with(USER_CONFIG.trim_end()), "everything before is byte-identical");
        assert!(out.contains("# BEGIN wardlight"));
        assert!(out.contains("Host prod-db\n    HostName 10.20.0.31\n    User deploy\n"));
        assert!(out.ends_with("# END wardlight\n"));
    }

    #[test]
    fn idempotent_and_replaces_in_place() {
        let block = render_block(&[host("a", "1.1.1.1")], |_| None);
        let once = apply_block(USER_CONFIG, &block).unwrap();
        let twice = apply_block(&once, &block).unwrap();
        assert_eq!(once, twice, "applying the same block twice changes nothing");

        // Move the block to the middle by hand: replacing keeps its position and the lines around it.
        let middle = USER_CONFIG.replace("Host *\n", &format!("{block}\nHost *\n"));
        let block2 = render_block(&[host("b", "2.2.2.2")], |_| None);
        let replaced = apply_block(&middle, &block2).unwrap();
        assert!(replaced.contains("Host b\n") && !replaced.contains("Host a\n"));
        let after = replaced.split("# END wardlight\n").nth(1).unwrap();
        assert_eq!(after, "\nHost *\n    AddKeysToAgent yes\n");
        assert!(replaced.starts_with("# my settings\nInclude ~/.orbstack/ssh/config\n"));
        assert_eq!(import_hosts(&replaced).len(), 3, "managed hosts are not re-imported");
    }

    #[test]
    fn remove_and_empty_files() {
        let block = render_block(&[host("a", "1.1.1.1")], |_| None);
        let with = apply_block(USER_CONFIG, &block).unwrap();
        assert_eq!(remove_block(&with).unwrap(), format!("{}\n\n", USER_CONFIG.trim_end()));
        assert_eq!(apply_block("", &block).unwrap(), block);
    }

    #[test]
    fn broken_markers_are_refused() {
        assert!(matches!(apply_block("# BEGIN wardlight\nHost x\n", "x"), Err(Error::BrokenBlock)));
        assert!(matches!(apply_block("# END wardlight\n# BEGIN wardlight\n", "x"), Err(Error::BrokenBlock)));
    }

    #[test]
    fn renders_keys_ports_and_quotes() {
        let mut h = host("prod", "10.0.0.1");
        h.port = 2200;
        h.jump_host = "bastion".into();
        h.options = vec![("RemoteCommand".into(), "tmux new -A".into())];
        let b = render_block(&[h], |_| Some(Identity::File("~/.ssh/wardlight/deploy".into())));
        assert!(b.contains("    Port 2200\n"));
        assert!(b.contains("    IdentityFile ~/.ssh/wardlight/deploy\n    IdentitiesOnly yes\n"));
        assert!(b.contains("    ProxyJump bastion\n"));
        assert!(b.contains("    RemoteCommand \"tmux new -A\"\n"));
    }

    #[test]
    fn agent_keys_name_the_socket_and_the_public_key() {
        let b = render_block(&[host("prod", "10.0.0.1")], |_| {
            Some(Identity::Agent { socket: "~/.ssh/wardlight.sock".into(), public: "~/.ssh/wardlight/deploy.pub".into() })
        });
        assert!(b.contains("    IdentityAgent ~/.ssh/wardlight.sock\n    IdentityFile ~/.ssh/wardlight/deploy.pub\n    IdentitiesOnly yes\n"), "{b}");
    }

    #[test]
    fn write_backs_up_and_keeps_mode() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config");
        fs::write(&p, USER_CONFIG).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let new = apply_block(&read(&p).unwrap(), &render_block(&[host("x", "y")], |_| None)).unwrap();
        write(&p, &new, true).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("config.wardlight.bak")).unwrap(), USER_CONFIG);
        assert_eq!(read(&p).unwrap(), new);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o644);
        }
        assert_eq!(read(&dir.path().join("missing")).unwrap(), "");
    }

    #[test]
    fn pending_changes_by_alias() {
        let host = |alias: &str, user: &str| SshHost { alias: alias.into(), hostname: format!("{alias}.example"), user: user.into(), ..SshHost::default() };
        let before = render_block(&[host("a", "root"), host("b", "sam"), host("gone", "x")], |_| None);
        let existing = apply_block("Host *\n    ServerAliveInterval 30\n", &before).unwrap();
        let after = render_block(&[host("a", "deploy"), host("b", "sam"), host("new", "y")], |_| None);
        let p = pending(&existing, &after);
        assert_eq!(p.added, ["new"]);
        assert_eq!(p.changed, ["a"]);
        assert_eq!(p.removed, ["gone"]);
        assert_eq!(p.total(), 3);
        // Wildcard sections outside the block never count.
        assert_eq!(pending(&existing, &before).total(), 0);
        // No block yet: everything is new.
        assert_eq!(pending("Host x\n  User y\n", &after).added, ["a", "b", "new"]);
    }
}
