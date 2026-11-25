//! Key derivation (Argon2id) and authenticated encryption (XChaCha20-Poly1305).
//!
//! Argon2id produces 64 bytes from the master password and salt:
//!
//! * bytes `0..32` are the encryption key,
//! * bytes `32..64` are a verifier. Its SHA-256 (domain-separated) is stored
//!   in the file header so a wrong password can be told apart from a damaged
//!   file. This doesn't help an attacker: anyone holding the file can already
//!   test a guess by trying to decrypt it.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use rand::rngs::OsRng;
use secrecy::{ExposeSecret, SecretBox};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{Error, Result};

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;
pub const CHECK_LEN: usize = 32;
const KDF_OUT_LEN: usize = KEY_LEN + 32;

/// Argon2id cost parameters, stored in each file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m_cost_kib: u32,
    /// Iterations.
    pub t_cost: u32,
    /// Lanes.
    pub p_cost: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes, 1 lane: about 0.3 s on a 2024 laptop, well above
    /// OWASP's Argon2id minimum (19 MiB, t=2).
    pub const DEFAULT: Self = Self { m_cost_kib: 64 * 1024, t_cost: 3, p_cost: 1 };

    /// Deliberately weak, for tests only.
    pub const INSECURE_FAST: Self = Self { m_cost_kib: 64, t_cost: 1, p_cost: 1 };

    /// Rejects parameters that are unusable, or so large that opening a
    /// hostile file would exhaust memory (4 GiB) or time.
    pub fn validate(&self) -> Result<()> {
        let ok = self.p_cost >= 1
            && self.p_cost <= 16
            && self.t_cost >= 1
            && self.t_cost <= 64
            && self.m_cost_kib >= 8 * self.p_cost
            && self.m_cost_kib <= 4 * 1024 * 1024;
        if ok { Ok(()) } else { Err(Error::BadKdfParams) }
    }
}

impl Default for KdfParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The key derived from the master password. Zeroized on drop; never printed.
pub struct MasterKey {
    raw: SecretBox<[u8; KDF_OUT_LEN]>,
}

impl MasterKey {
    /// Runs Argon2id over `password` and `salt`.
    pub fn derive(password: &str, salt: &[u8; SALT_LEN], params: KdfParams) -> Result<Self> {
        params.validate()?;
        let p = Params::new(params.m_cost_kib, params.t_cost, params.p_cost, Some(KDF_OUT_LEN)).map_err(|e| Error::Kdf(e.to_string()))?;
        let mut out = Box::new([0u8; KDF_OUT_LEN]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
            .hash_password_into(password.as_bytes(), salt, &mut out[..])
            .map_err(|e| Error::Kdf(e.to_string()))?;
        Ok(Self { raw: SecretBox::new(out) })
    }

    /// Rebuilds a key from [`MasterKey::to_raw`] output (OS keychain unlock).
    pub fn from_raw(raw: &[u8]) -> Result<Self> {
        let arr: [u8; KDF_OUT_LEN] = raw.try_into().map_err(|_| Error::WrongPassword)?;
        Ok(Self { raw: SecretBox::new(Box::new(arr)) })
    }

    /// The full derived key material, for storing in the OS keychain.
    pub fn to_raw(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.raw.expose_secret().to_vec())
    }

    fn enc_key(&self) -> &[u8] {
        &self.raw.expose_secret()[..KEY_LEN]
    }

    /// The public password check stored in the header.
    pub fn check(&self) -> [u8; CHECK_LEN] {
        let mut h = Sha256::new();
        h.update(b"wardlight/check/v1");
        h.update(&self.raw.expose_secret()[KEY_LEN..]);
        h.finalize().into()
    }

    /// True when this key matches a header's stored check (constant time).
    pub fn matches(&self, check: &[u8; CHECK_LEN]) -> bool {
        let mine = self.check();
        mine.iter().zip(check).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }

    /// Encrypts `plaintext`, authenticating `aad` alongside it.
    pub fn seal(&self, nonce: &[u8; NONCE_LEN], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let cipher = XChaCha20Poly1305::new_from_slice(self.enc_key()).expect("32-byte key");
        cipher.encrypt(XNonce::from_slice(nonce), Payload { msg: plaintext, aad }).map_err(|_| Error::Format("encryption failed".into()))
    }

    /// Decrypts and verifies. Any change to `aad` or `ciphertext` fails with [`Error::Tampered`].
    pub fn open(&self, nonce: &[u8; NONCE_LEN], aad: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let cipher = XChaCha20Poly1305::new_from_slice(self.enc_key()).expect("32-byte key");
        cipher.decrypt(XNonce::from_slice(nonce), Payload { msg: ciphertext, aad }).map(Zeroizing::new).map_err(|_| Error::Tampered)
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

/// Fresh random bytes from the OS.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: KdfParams = KdfParams::INSECURE_FAST;

    #[test]
    fn derive_is_deterministic_and_salted() {
        let salt = [7u8; SALT_LEN];
        let a = MasterKey::derive("correct horse", &salt, P).unwrap();
        let b = MasterKey::derive("correct horse", &salt, P).unwrap();
        let c = MasterKey::derive("correct horse", &[8u8; SALT_LEN], P).unwrap();
        assert_eq!(a.check(), b.check());
        assert_ne!(a.check(), c.check());
        assert!(a.matches(&b.check()));
        assert!(!a.matches(&c.check()));
    }

    #[test]
    fn seal_open_round_trip() {
        let key = MasterKey::derive("pw", &[1; SALT_LEN], P).unwrap();
        let nonce = random_bytes::<NONCE_LEN>();
        let ct = key.seal(&nonce, b"hdr", b"payload").unwrap();
        assert_eq!(&*key.open(&nonce, b"hdr", &ct).unwrap(), b"payload");
        assert!(matches!(key.open(&nonce, b"HDR", &ct), Err(Error::Tampered)));
        let mut bad = ct.clone();
        bad[0] ^= 1;
        assert!(matches!(key.open(&nonce, b"hdr", &bad), Err(Error::Tampered)));
    }

    #[test]
    fn raw_round_trip_and_redacted_debug() {
        let key = MasterKey::derive("pw", &[1; SALT_LEN], P).unwrap();
        let again = MasterKey::from_raw(&key.to_raw()).unwrap();
        assert_eq!(key.check(), again.check());
        assert_eq!(format!("{key:?}"), "MasterKey(<redacted>)");
    }

    #[test]
    fn rejects_hostile_params() {
        assert!(KdfParams { m_cost_kib: u32::MAX, t_cost: 1, p_cost: 1 }.validate().is_err());
        assert!(KdfParams { m_cost_kib: 64, t_cost: 0, p_cost: 1 }.validate().is_err());
        assert!(KdfParams::DEFAULT.validate().is_ok());
    }
}
