//! The vault file on disk: create, unlock, save atomically, keep rolling backups.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::container::{self, Kind};
use crate::crypto::{KdfParams, MasterKey, SALT_LEN, random_bytes};
use crate::model::{SCHEMA, Vault};
use crate::{Error, Result};

/// An unlocked vault's key material. Dropping it zeroizes the key, which is
/// what "lock" means.
#[derive(Debug)]
pub struct Session {
    key: MasterKey,
    salt: [u8; SALT_LEN],
    kdf: KdfParams,
}

impl Session {
    pub fn key(&self) -> &MasterKey {
        &self.key
    }

    pub fn salt(&self) -> [u8; SALT_LEN] {
        self.salt
    }

    pub fn kdf(&self) -> KdfParams {
        self.kdf
    }

    /// Seals `payload` as `kind` under this session's key.
    pub fn seal(&self, kind: Kind, payload: &[u8]) -> Result<Vec<u8>> {
        container::seal(kind, &self.key, self.salt, self.kdf, payload)
    }
}

/// The vault file and its rolling `.bak` copies.
#[derive(Clone, Debug)]
pub struct VaultFile {
    path: PathBuf,
    keep_backups: usize,
}

pub(crate) fn encode(vault: &Vault) -> Result<Zeroizing<Vec<u8>>> {
    serde_json::to_vec(vault).map(Zeroizing::new).map_err(|e| Error::Format(e.to_string()))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Vault> {
    let v: Vault = serde_json::from_slice(bytes).map_err(|e| Error::Format(e.to_string()))?;
    if v.schema > SCHEMA {
        return Err(Error::Format(format!("vault schema {} is newer than this app", v.schema)));
    }
    Ok(v)
}

impl VaultFile {
    /// The rolling backup count is 3.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), keep_backups: 3 }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// `vault.ward.bak1` (newest) ... `vault.ward.bak3` (oldest).
    pub fn backup_path(&self, n: usize) -> PathBuf {
        let mut s = self.path.clone().into_os_string();
        s.push(format!(".bak{n}"));
        PathBuf::from(s)
    }

    /// Creates a new vault file. Fails if one already exists.
    pub fn create(&self, password: &str, kdf: KdfParams, vault: &Vault) -> Result<Session> {
        if self.exists() {
            return Err(Error::AlreadyExists);
        }
        let salt = random_bytes();
        let key = MasterKey::derive(password, &salt, kdf)?;
        let session = Session { key, salt, kdf };
        self.save(&session, vault)?;
        Ok(session)
    }

    /// Reads and decrypts the vault with the master password.
    pub fn unlock(&self, password: &str) -> Result<(Vault, Session)> {
        let bytes = fs::read(&self.path)?;
        let (header, key, pt) = container::open(&bytes, password)?;
        container::expect_kind(&header, Kind::Vault)?;
        Ok((decode(&pt)?, Session { key, salt: header.salt, kdf: header.kdf }))
    }

    /// Unlocks with key material previously saved in the OS keychain.
    pub fn unlock_with_key(&self, raw_key: &[u8]) -> Result<(Vault, Session)> {
        let bytes = fs::read(&self.path)?;
        let key = MasterKey::from_raw(raw_key)?;
        let (header, pt) = container::open_with_key(&bytes, &key)?;
        container::expect_kind(&header, Kind::Vault)?;
        Ok((decode(&pt)?, Session { key, salt: header.salt, kdf: header.kdf }))
    }

    /// Encrypts and writes the vault: rotate `.bak` files, then write a temp
    /// file, fsync it and rename it over the vault.
    pub fn save(&self, session: &Session, vault: &Vault) -> Result<()> {
        let payload = encode(vault)?;
        let bytes = session.seal(Kind::Vault, &payload)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        self.rotate_backups()?;
        write_atomic(&self.path, &bytes)?;
        Ok(())
    }

    /// Re-encrypts under a new master password (new salt), returning the new session.
    pub fn change_password(&self, vault: &Vault, new_password: &str, kdf: KdfParams) -> Result<Session> {
        let salt = random_bytes();
        let key = MasterKey::derive(new_password, &salt, kdf)?;
        let session = Session { key, salt, kdf };
        self.save(&session, vault)?;
        Ok(session)
    }

    fn rotate_backups(&self) -> Result<()> {
        if self.keep_backups == 0 || !self.path.exists() {
            return Ok(());
        }
        let oldest = self.backup_path(self.keep_backups);
        if oldest.exists() {
            fs::remove_file(&oldest)?;
        }
        for n in (1..self.keep_backups).rev() {
            let from = self.backup_path(n);
            if from.exists() {
                fs::rename(&from, self.backup_path(n + 1))?;
            }
        }
        // Copy, don't move: the live file must exist until the new one replaces it.
        let bak1 = self.backup_path(1);
        fs::copy(&self.path, &bak1)?;
        restrict_permissions(&bak1)?;
        Ok(())
    }
}

/// Writes `bytes` to `path` atomically: a temp file in the same directory,
/// fsync, rename, then fsync the directory (Unix). The file is 0600 on Unix.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| Error::Format("path has no file name".into()))?;
    let tmp = dir.join(format!(".{}.{:08x}.tmp", name.to_string_lossy(), u32::from_le_bytes(random_bytes())));
    let result = (|| -> Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Sets 0600 on Unix; a no-op elsewhere (the data dir is per-user on Windows).
pub fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    let _ = path;
    Ok(())
}
