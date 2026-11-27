//! SSH key pairs: generate, import, export.

use std::fs;
use std::io::Write;
use std::path::Path;

use rand::rngs::OsRng;
use ssh_key::private::{KeypairData, RsaKeypair};
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey};
use wardlight_vault::{Hidden, SshKey};

use crate::{Error, Result};

/// A decrypted key pair, ready to store in the vault.
#[derive(Debug, Clone)]
pub struct KeyPair {
    /// `ssh-ed25519`, `ssh-rsa`, ...
    pub algorithm: String,
    /// `authorized_keys` line, with the comment.
    pub public_openssh: String,
    /// `SHA256:...`
    pub fingerprint: String,
    pub comment: String,
    /// Unencrypted OpenSSH private key. It only lives inside the encrypted vault.
    pub private_openssh: Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ed25519,
    /// RSA with the given modulus size in bits (4096 recommended).
    Rsa(usize),
}

fn err(e: impl std::fmt::Display) -> Error {
    Error::Key(e.to_string())
}

fn describe(key: &PrivateKey) -> Result<KeyPair> {
    Ok(KeyPair {
        algorithm: key.algorithm().as_str().to_owned(),
        public_openssh: key.public_key().to_openssh().map_err(err)?,
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        comment: key.comment().to_owned(),
        private_openssh: Hidden::new(key.to_openssh(LineEnding::LF).map_err(err)?.as_str()),
    })
}

/// Generates a new key pair from OS randomness.
pub fn generate(kind: Kind, comment: &str) -> Result<KeyPair> {
    let key = match kind {
        Kind::Ed25519 => {
            let mut k = PrivateKey::random(&mut OsRng, Algorithm::Ed25519).map_err(err)?;
            k.set_comment(comment);
            k
        }
        Kind::Rsa(bits) => {
            if !(2048..=8192).contains(&bits) {
                return Err(Error::Key("RSA keys must be 2048 to 8192 bits".into()));
            }
            let kp = RsaKeypair::random(&mut OsRng, bits).map_err(err)?;
            PrivateKey::new(KeypairData::from(kp), comment).map_err(err)?
        }
    };
    describe(&key)
}

/// Imports an OpenSSH private key (`-----BEGIN OPENSSH PRIVATE KEY-----`).
/// Encrypted keys need `passphrase`.
pub fn import(text: &str, passphrase: Option<&str>) -> Result<KeyPair> {
    let text = text.trim();
    if text.contains("BEGIN RSA PRIVATE KEY") || text.contains("BEGIN PRIVATE KEY") || text.contains("BEGIN EC PRIVATE KEY") {
        return Err(Error::Key(
            "this is a PEM key; convert it to the OpenSSH format first with `ssh-keygen -p -f <file>` (it rewrites the file in place)"
                .into(),
        ));
    }
    let key = PrivateKey::from_openssh(text).map_err(|e| Error::Key(format!("not an OpenSSH private key ({e})")))?;
    let key = if key.is_encrypted() {
        match passphrase.filter(|p| !p.is_empty()) {
            None => return Err(Error::NeedsPassphrase),
            Some(p) => key.decrypt(p).map_err(|_| Error::WrongPassphrase)?,
        }
    } else {
        key
    };
    describe(&key)
}

/// Is this OpenSSH private key text encrypted? (`None` if it doesn't parse.)
pub fn is_encrypted(text: &str) -> Option<bool> {
    PrivateKey::from_openssh(text.trim()).ok().map(|k| k.is_encrypted())
}

/// The private key in OpenSSH format, encrypted with `passphrase`
/// (bcrypt-pbkdf + AES-256-CTR, what `ssh-keygen` produces). An empty
/// passphrase exports it unencrypted.
pub fn export_private(private_openssh: &Hidden, passphrase: &str) -> Result<Hidden> {
    let key = PrivateKey::from_openssh(private_openssh.expose()).map_err(err)?;
    if passphrase.is_empty() {
        return Ok(private_openssh.clone());
    }
    let enc = key.encrypt(&mut OsRng, passphrase).map_err(err)?;
    Ok(Hidden::new(enc.to_openssh(LineEnding::LF).map_err(err)?.as_str()))
}

/// Writes `<path>` (0600) and `<path>.pub` (0644). Refuses to overwrite an
/// existing private key unless `overwrite`.
pub fn write_key_files(path: &Path, private_text: &Hidden, public_openssh: &str, overwrite: bool) -> Result<()> {
    if path.exists() && !overwrite {
        return Err(Error::Key(format!("{} already exists", path.display())));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
    }
    write_with_mode(path, private_text.expose().as_bytes(), 0o600)?;
    let mut pub_path = path.as_os_str().to_owned();
    pub_path.push(".pub");
    write_with_mode(Path::new(&pub_path), format!("{}\n", public_openssh.trim()).as_bytes(), 0o644)?;
    Ok(())
}

fn write_with_mode(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode);
    }
    let _ = mode;
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    // An existing file keeps its old mode with `mode()`; set it explicitly.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

/// Builds the vault record for a key pair.
pub fn to_vault(kp: KeyPair, name: &str) -> SshKey {
    SshKey {
        name: name.to_owned(),
        algorithm: kp.algorithm,
        public_key: kp.public_openssh,
        fingerprint: kp.fingerprint,
        private_key: kp.private_openssh,
        comment: kp.comment,
        ..SshKey::default()
    }
}

/// A short type label for a public key line: `ed25519`, `rsa 4096`,
/// `ecdsa p256`. Falls back to the algorithm name.
pub fn type_label(public_openssh: &str) -> String {
    let Ok(key) = ssh_key::PublicKey::from_openssh(public_openssh.trim()) else {
        return public_openssh.split_whitespace().next().unwrap_or("").trim_start_matches("ssh-").to_owned();
    };
    match key.key_data() {
        ssh_key::public::KeyData::Ed25519(_) => "ed25519".into(),
        ssh_key::public::KeyData::Rsa(r) => {
            let bytes = r.n.as_positive_bytes().map(|b| b.len()).unwrap_or(0);
            format!("rsa {}", bytes * 8)
        }
        ssh_key::public::KeyData::Ecdsa(e) => format!("ecdsa {}", e.curve().as_str().trim_start_matches("nist")),
        _ => key.algorithm().as_str().trim_start_matches("ssh-").to_owned(),
    }
}

/// A file-name-safe slug for a key name (`deploy-2026`).
pub fn slug(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_owned();
    if s.is_empty() { "key".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed25519_generate_describe() {
        let kp = generate(Kind::Ed25519, "sam@laptop").unwrap();
        assert_eq!(kp.algorithm, "ssh-ed25519");
        assert!(kp.public_openssh.starts_with("ssh-ed25519 AAAA"));
        assert!(kp.public_openssh.ends_with(" sam@laptop"));
        assert!(kp.fingerprint.starts_with("SHA256:"));
        assert!(kp.private_openssh.expose().starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(!format!("{kp:?}").contains("OPENSSH PRIVATE"), "Debug must not print the key");
    }

    #[test]
    fn rsa_generate() {
        // 2048 keeps the test quick; the app generates 4096.
        let kp = generate(Kind::Rsa(2048), "rsa test").unwrap();
        assert_eq!(kp.algorithm, "ssh-rsa");
        assert!(generate(Kind::Rsa(1024), "").is_err());
    }

    #[test]
    fn export_encrypted_then_import() {
        let kp = generate(Kind::Ed25519, "roundtrip").unwrap();
        let enc = export_private(&kp.private_openssh, "correct horse").unwrap();
        assert_ne!(enc, kp.private_openssh);
        assert_eq!(is_encrypted(enc.expose()), Some(true));
        assert!(matches!(import(enc.expose(), None), Err(Error::NeedsPassphrase)));
        assert!(matches!(import(enc.expose(), Some("nope")), Err(Error::WrongPassphrase)));
        let back = import(enc.expose(), Some("correct horse")).unwrap();
        assert_eq!(back.public_openssh, kp.public_openssh);
        assert_eq!(back.fingerprint, kp.fingerprint);
        // Unencrypted import works without a passphrase.
        assert_eq!(import(kp.private_openssh.expose(), None).unwrap().fingerprint, kp.fingerprint);
    }

    #[test]
    fn pem_keys_get_a_helpful_error() {
        let e = import("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----", None).unwrap_err();
        assert!(e.to_string().contains("ssh-keygen -p"));
        assert!(import("hello", None).is_err());
    }

    #[test]
    fn writes_key_files_with_modes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys").join("deploy");
        let kp = generate(Kind::Ed25519, "deploy").unwrap();
        let enc = export_private(&kp.private_openssh, "pw").unwrap();
        write_key_files(&path, &enc, &kp.public_openssh, false).unwrap();
        assert!(write_key_files(&path, &enc, &kp.public_openssh, false).is_err(), "no silent overwrite");
        write_key_files(&path, &enc, &kp.public_openssh, true).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(path.with_extension("pub")).unwrap().permissions().mode() & 0o777, 0o644);
        }
        let read_back = fs::read_to_string(&path).unwrap();
        assert_eq!(import(&read_back, Some("pw")).unwrap().fingerprint, kp.fingerprint);
    }

    #[test]
    fn type_labels() {
        let ed = generate(Kind::Ed25519, "x").unwrap();
        assert_eq!(type_label(&ed.public_openssh), "ed25519");
        let rsa = generate(Kind::Rsa(2048), "x").unwrap();
        assert_eq!(type_label(&rsa.public_openssh), "rsa 2048");
        assert_eq!(type_label("ssh-foo AAAA"), "foo");
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Deploy 2026!"), "deploy-2026");
        assert_eq!(slug("  "), "key");
        let v = to_vault(generate(Kind::Ed25519, "x").unwrap(), "Laptop");
        assert_eq!(v.name, "Laptop");
        assert!(v.public_key.starts_with("ssh-ed25519"));
    }
}
