//! Encrypted `.wardlight` backups.
//!
//! A backup is the same container as the vault file with `kind = backup`. Its
//! payload is a [`BackupPayload`]: a [`Manifest`] (app version, counts,
//! created time) plus the whole vault. The manifest sits inside the
//! ciphertext, so even entry counts aren't readable without the password.
//!
//! Manual exports use a backup password chosen at export time. Scheduled
//! auto-backups reuse the vault's own key, salt and KDF settings, so they
//! open with the master password and need no prompt.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::container::{self, Kind};
use crate::crypto::{KdfParams, MasterKey, random_bytes};
use crate::model::{Counts, Vault};
use crate::store::{Session, write_atomic};
use crate::time::{Millis, now_ms, to_file_stamp};
use crate::{Error, Result};

pub const EXTENSION: &str = "wardlight";
const AUTO_PREFIX: &str = "wardlight-auto-";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub app_version: String,
    pub created_at: Millis,
    pub counts: Counts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackupPayload {
    pub manifest: Manifest,
    pub vault: Vault,
}

impl BackupPayload {
    pub fn new(vault: Vault, app_version: &str) -> Self {
        let manifest = Manifest { app: "Wardlight".into(), app_version: app_version.into(), created_at: now_ms(), counts: vault.counts() };
        Self { manifest, vault }
    }

    fn encode(&self) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        serde_json::to_vec(self).map(zeroize::Zeroizing::new).map_err(|e| Error::Format(e.to_string()))
    }
}

/// Encrypts a backup under its own password.
pub fn export(vault: &Vault, backup_password: &str, kdf: KdfParams, app_version: &str) -> Result<Vec<u8>> {
    let salt = random_bytes();
    let key = MasterKey::derive(backup_password, &salt, kdf)?;
    let payload = BackupPayload::new(vault.clone(), app_version).encode()?;
    container::seal(Kind::Backup, &key, salt, kdf, &payload)
}

/// Encrypts a backup under the unlocked vault's key (opens with the master password).
pub fn export_with_session(vault: &Vault, session: &Session, app_version: &str) -> Result<Vec<u8>> {
    let payload = BackupPayload::new(vault.clone(), app_version).encode()?;
    session.seal(Kind::Backup, &payload)
}

/// Decrypts a backup. Vault files are accepted too, so a raw vault (or one of
/// its `.bak` copies) can be restored; they get a synthesized manifest.
pub fn open(bytes: &[u8], password: &str) -> Result<BackupPayload> {
    let (header, _key, pt) = container::open(bytes, password)?;
    decode_payload(header.kind, &pt)
}

/// Opens a backup made under the unlocked vault's key (scheduled backups and
/// exports that used the master password) without deriving the key again.
/// Fails with [`Error::WrongPassword`] when it was sealed under another key.
pub fn open_with_session(bytes: &[u8], session: &Session) -> Result<BackupPayload> {
    let (header, pt) = container::open_with_key(bytes, session.key())?;
    decode_payload(header.kind, &pt)
}

/// Is this a Wardlight container (vault or backup), going by its header?
pub fn is_container(bytes: &[u8]) -> bool {
    container::Header::decode(bytes).is_ok()
}

fn decode_payload(kind: Kind, pt: &[u8]) -> Result<BackupPayload> {
    match kind {
        Kind::Backup => serde_json::from_slice(pt).map_err(|e| Error::Format(e.to_string())),
        Kind::Vault => {
            let vault = crate::store::decode(pt)?;
            let mut p = BackupPayload::new(vault, "unknown");
            p.manifest.created_at = 0;
            Ok(p)
        }
    }
}

/// Writes backup bytes to `path` atomically with 0600 permissions.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic(path, bytes)
}

/// Writes a scheduled backup into `dir` and deletes the oldest ones so that at
/// most `keep` remain. Returns the new file's path.
pub fn auto_backup(dir: &Path, vault: &Vault, session: &Session, app_version: &str, keep: usize) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let bytes = export_with_session(vault, session, app_version)?;
    let mut path = dir.join(format!("{AUTO_PREFIX}{}.{EXTENSION}", to_file_stamp(now_ms())));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{AUTO_PREFIX}{}-{n}.{EXTENSION}", to_file_stamp(now_ms())));
    }
    write_atomic(&path, &bytes)?;
    prune(dir, keep.max(1))?;
    Ok(path)
}

/// Scheduled backups in `dir`, oldest first. Only files Wardlight named are listed.
pub fn list_auto_backups(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.starts_with(AUTO_PREFIX) && name.ends_with(&format!(".{EXTENSION}"))
            })
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    files.sort();
    Ok(files)
}

fn prune(dir: &Path, keep: usize) -> Result<()> {
    let files = list_auto_backups(dir)?;
    if files.len() > keep {
        for old in &files[..files.len() - keep] {
            fs::remove_file(old)?;
        }
    }
    Ok(())
}
