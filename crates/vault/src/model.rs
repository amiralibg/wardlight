//! The vault's contents. Everything here is serialized as JSON inside the
//! encrypted container. Secret fields use [`Hidden`].

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Hidden;
use crate::time::{Millis, now_ms};

pub const SCHEMA: u32 = 1;
/// How many old passwords an entry remembers.
pub const HISTORY_LIMIT: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vault {
    pub schema: u32,
    pub entries: Vec<Entry>,
    pub ssh_keys: Vec<SshKey>,
    pub ssh_hosts: Vec<SshHost>,
    /// Folders the user created, including empty ones. Entries may also name
    /// folders not listed here (from imports); [`Vault::all_folders`] merges both.
    pub folders: Vec<String>,
    /// Browsers that may fill logins. They belong to this computer, so a
    /// merge leaves them alone.
    pub browsers: Vec<AllowedBrowser>,
}

impl Default for Vault {
    fn default() -> Self {
        Self { schema: SCHEMA, entries: Vec::new(), ssh_keys: Vec::new(), ssh_hosts: Vec::new(), folders: Vec::new(), browsers: Vec::new() }
    }
}

/// A browser profile the person allowed. Kept in the vault, so nothing else
/// on the computer can add one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedBrowser {
    pub name: String,
    /// SHA-256 of the token its extension keeps, in hex.
    pub proof: String,
    pub added_at: Millis,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub entries: usize,
    pub ssh_keys: usize,
    pub ssh_hosts: usize,
}

impl Vault {
    pub fn counts(&self) -> Counts {
        Counts { entries: self.entries.len(), ssh_keys: self.ssh_keys.len(), ssh_hosts: self.ssh_hosts.len() }
    }

    pub fn entry(&self, id: Uuid) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn entry_mut(&mut self, id: Uuid) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn remove_entry(&mut self, id: Uuid) -> Option<Entry> {
        let i = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(i))
    }

    pub fn ssh_key(&self, id: Uuid) -> Option<&SshKey> {
        self.ssh_keys.iter().find(|k| k.id == id)
    }

    pub fn ssh_host(&self, id: Uuid) -> Option<&SshHost> {
        self.ssh_hosts.iter().find(|h| h.id == id)
    }

    /// Sorted, de-duplicated folder names: declared ones plus any used by entries.
    pub fn all_folders(&self) -> Vec<String> {
        let mut f: Vec<String> = self.folders.iter().cloned().chain(self.entries.iter().filter_map(|e| e.folder.clone())).collect();
        f.sort_by_key(|s| s.to_lowercase());
        f.dedup();
        f
    }

    /// Sorted, de-duplicated tags across entries and hosts.
    pub fn all_tags(&self) -> Vec<String> {
        let mut t: Vec<String> = self
            .entries
            .iter()
            .flat_map(|e| e.tags.iter().cloned())
            .chain(self.ssh_hosts.iter().flat_map(|h| h.tags.iter().cloned()))
            .collect();
        t.sort_by_key(|s| s.to_lowercase());
        t.dedup();
        t
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PasswordChange {
    pub password: Hidden,
    /// When this password stopped being current.
    pub changed_at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub id: Uuid,
    pub title: String,
    pub username: String,
    pub password: Hidden,
    pub url: String,
    pub notes: Hidden,
    pub tags: Vec<String>,
    pub folder: Option<String>,
    pub favorite: bool,
    /// An `otpauth://` URI or a bare base32 secret; empty when unused.
    pub totp: Hidden,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// Newest first.
    pub history: Vec<PasswordChange>,
}

impl Default for Entry {
    fn default() -> Self {
        let now = now_ms();
        Self {
            id: Uuid::new_v4(),
            title: String::new(),
            username: String::new(),
            password: Hidden::default(),
            url: String::new(),
            notes: Hidden::default(),
            tags: Vec::new(),
            folder: None,
            favorite: false,
            totp: Hidden::default(),
            created_at: now,
            updated_at: now,
            history: Vec::new(),
        }
    }
}

impl Entry {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), ..Self::default() }
    }

    /// Replaces the password, moving the old one into history.
    pub fn set_password(&mut self, password: Hidden) {
        if password == self.password {
            return;
        }
        let old = std::mem::replace(&mut self.password, password);
        if !old.is_empty() {
            self.remember(old, now_ms());
        }
        self.touch();
    }

    /// Adds a previous password to history (deduplicated, capped).
    pub fn remember(&mut self, password: Hidden, changed_at: Millis) {
        if password == self.password || self.history.iter().any(|h| h.password == password) {
            return;
        }
        self.history.insert(0, PasswordChange { password, changed_at });
        self.history.sort_by(|a, b| b.changed_at.cmp(&a.changed_at));
        self.history.truncate(HISTORY_LIMIT);
    }

    pub fn touch(&mut self) {
        self.updated_at = now_ms().max(self.updated_at + 1);
    }

    /// Equal apart from timestamps and history: "the same login".
    pub fn same_content(&self, o: &Self) -> bool {
        self.title == o.title
            && self.username == o.username
            && self.password == o.password
            && self.url == o.url
            && self.notes == o.notes
            && self.tags == o.tags
            && self.folder == o.folder
            && self.favorite == o.favorite
            && self.totp == o.totp
    }

    /// The host part of the URL, for display and favicon-free monograms.
    pub fn domain(&self) -> &str {
        let s = self.url.trim();
        let s = s.split_once("://").map_or(s, |(_, r)| r);
        let s = s.split(['/', '?', '#']).next().unwrap_or("");
        let s = s.rsplit_once('@').map_or(s, |(_, h)| h);
        let s = s.split(':').next().unwrap_or("");
        s.strip_prefix("www.").unwrap_or(s)
    }
}

/// When the SSH agent may use a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRule {
    /// Ask the first time each app uses it, until the vault locks.
    #[default]
    Ask,
    /// Ask for every signature.
    Each,
    /// Don't ask while the vault is unlocked.
    Always,
    /// Keep it out of the agent.
    Off,
}

/// A stored SSH key pair. The private key is kept unencrypted *inside* the
/// encrypted vault, in OpenSSH format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshKey {
    pub id: Uuid,
    pub name: String,
    /// `ssh-ed25519`, `ssh-rsa`, `ecdsa-sha2-nistp256`, ...
    pub algorithm: String,
    /// One line, `authorized_keys` format.
    pub public_key: String,
    /// `SHA256:...`
    pub fingerprint: String,
    pub private_key: Hidden,
    pub comment: String,
    pub agent: AgentRule,
    pub created_at: Millis,
    pub updated_at: Millis,
}

impl Default for SshKey {
    fn default() -> Self {
        let now = now_ms();
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            algorithm: String::new(),
            public_key: String::new(),
            fingerprint: String::new(),
            private_key: Hidden::default(),
            comment: String::new(),
            agent: AgentRule::default(),
            created_at: now,
            updated_at: now,
        }
    }
}

impl SshKey {
    pub fn same_content(&self, o: &Self) -> bool {
        self.name == o.name && self.public_key == o.public_key && self.private_key == o.private_key && self.comment == o.comment && self.agent == o.agent
    }
}

/// A port on this computer that leads to one the server can reach
/// (`ssh -L`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tunnel {
    pub id: Uuid,
    pub name: String,
    pub local_port: u16,
    /// As the server sees it; `localhost` is the server itself.
    pub remote_host: String,
    pub remote_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshHost {
    pub id: Uuid,
    /// The `Host` alias.
    pub alias: String,
    pub hostname: String,
    pub port: u16,
    pub user: String,
    /// A key stored in the vault.
    pub key_id: Option<Uuid>,
    /// An `IdentityFile` path on disk (used for imported hosts and keys not in the vault).
    pub identity_file: Option<String>,
    /// `ProxyJump` target, usually another host's alias.
    pub jump_host: String,
    /// Other `Key value` options, in order.
    pub options: Vec<(String, String)>,
    pub tags: Vec<String>,
    pub tunnels: Vec<Tunnel>,
    /// Commands to run on the server with one click.
    pub commands: Vec<String>,
    /// The login whose password `sudo` asks for there.
    pub login_id: Option<Uuid>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

impl Default for SshHost {
    fn default() -> Self {
        let now = now_ms();
        Self {
            id: Uuid::new_v4(),
            alias: String::new(),
            hostname: String::new(),
            port: 22,
            user: String::new(),
            key_id: None,
            identity_file: None,
            jump_host: String::new(),
            options: Vec::new(),
            tags: Vec::new(),
            tunnels: Vec::new(),
            commands: Vec::new(),
            login_id: None,
            created_at: now,
            updated_at: now,
        }
    }
}

impl SshHost {
    /// Takes over an existing record: what an SSH config can't say (the
    /// linked key and login, tags, tunnels, commands) stays as it was.
    pub fn replacing(mut self, old: &Self) -> Self {
        self.id = old.id;
        self.created_at = old.created_at;
        self.key_id = old.key_id;
        self.login_id = old.login_id;
        self.tags = old.tags.clone();
        self.tunnels = old.tunnels.clone();
        self.commands = old.commands.clone();
        self
    }

    pub fn same_content(&self, o: &Self) -> bool {
        self.alias == o.alias
            && self.hostname == o.hostname
            && self.port == o.port
            && self.user == o.user
            && self.key_id == o.key_id
            && self.identity_file == o.identity_file
            && self.jump_host == o.jump_host
            && self.options == o.options
            && self.tags == o.tags
            && self.tunnels == o.tunnels
            && self.commands == o.commands
            && self.login_id == o.login_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_history() {
        let mut e = Entry::new("Mail");
        e.set_password("one".into());
        assert!(e.history.is_empty());
        e.set_password("two".into());
        e.set_password("three".into());
        e.set_password("three".into());
        let h: Vec<&str> = e.history.iter().map(|h| h.password.expose()).collect();
        assert_eq!(h, ["two", "one"]);
        for i in 0..40 {
            e.set_password(format!("p{i}").into());
        }
        assert_eq!(e.history.len(), HISTORY_LIMIT);
    }

    #[test]
    fn domain_extraction() {
        let mut e = Entry::new("x");
        for (url, d) in [
            ("https://www.github.com/login?x=1", "github.com"),
            ("http://user@example.org:8080/", "example.org"),
            ("mail.proton.me", "mail.proton.me"),
            ("", ""),
        ] {
            e.url = url.into();
            assert_eq!(e.domain(), d);
        }
    }

    #[test]
    fn debug_never_leaks() {
        let mut e = Entry::new("Bank");
        e.password = "p@ssw0rd!".into();
        e.notes = "pin 1234".into();
        e.totp = "JBSWY3DPEHPK3PXP".into();
        let dbg = format!("{:?}", Vault { entries: vec![e], ..Vault::default() });
        for secret in ["p@ssw0rd!", "pin 1234", "JBSWY3DPEHPK3PXP"] {
            assert!(!dbg.contains(secret));
        }
    }

    #[test]
    fn folders_and_tags_are_merged() {
        let mut v = Vault { folders: vec!["Work".into()], ..Vault::default() };
        let mut e = Entry::new("a");
        e.folder = Some("Banking".into());
        e.tags = vec!["2fa".into(), "money".into()];
        v.entries.push(e);
        assert_eq!(v.all_folders(), ["Banking", "Work"]);
        assert_eq!(v.all_tags(), ["2fa", "money"]);
    }
}
