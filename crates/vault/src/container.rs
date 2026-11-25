//! The on-disk container shared by vault files and `.wardlight` backups.
//!
//! ```text
//! offset size  field
//!      0    4  magic "WARD"
//!      4    2  format version (u16 LE), currently 1
//!      6    1  kind: 1 = vault, 2 = backup
//!      7    1  reserved, 0
//!      8    4  Argon2id memory, KiB (u32 LE)
//!     12    4  Argon2id iterations (u32 LE)
//!     16    4  Argon2id lanes (u32 LE)
//!     20   16  salt
//!     36   24  XChaCha20-Poly1305 nonce (fresh for every write)
//!     60   32  password check: SHA-256("wardlight/check/v1" || verifier)
//!     92    …  ciphertext of the JSON payload + 16-byte Poly1305 tag
//! ```
//!
//! The whole 92-byte header is the AEAD's associated data, so changing any
//! header byte (including the KDF settings) makes decryption fail.

use zeroize::Zeroizing;

use crate::crypto::{CHECK_LEN, KdfParams, MasterKey, NONCE_LEN, SALT_LEN, random_bytes};
use crate::{Error, Result};

pub const MAGIC: [u8; 4] = *b"WARD";
pub const VERSION: u16 = 1;
pub const HEADER_LEN: usize = 92;
const TAG_LEN: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Vault = 1,
    Backup = 2,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Vault => "vault",
            Kind::Backup => "backup",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u16,
    pub kind: Kind,
    pub kdf: KdfParams,
    pub salt: [u8; SALT_LEN],
    pub nonce: [u8; NONCE_LEN],
    pub check: [u8; CHECK_LEN],
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..6].copy_from_slice(&self.version.to_le_bytes());
        b[6] = self.kind as u8;
        b[8..12].copy_from_slice(&self.kdf.m_cost_kib.to_le_bytes());
        b[12..16].copy_from_slice(&self.kdf.t_cost.to_le_bytes());
        b[16..20].copy_from_slice(&self.kdf.p_cost.to_le_bytes());
        b[20..36].copy_from_slice(&self.salt);
        b[36..60].copy_from_slice(&self.nonce);
        b[60..92].copy_from_slice(&self.check);
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 4 || bytes[0..4] != MAGIC {
            return Err(Error::NotAWardFile);
        }
        if bytes.len() < 6 {
            return Err(Error::Truncated);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        if bytes.len() < HEADER_LEN + TAG_LEN {
            return Err(Error::Truncated);
        }
        let kind = match bytes[6] {
            1 => Kind::Vault,
            2 => Kind::Backup,
            _ => return Err(Error::NotAWardFile),
        };
        let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let kdf = KdfParams { m_cost_kib: u32_at(8), t_cost: u32_at(12), p_cost: u32_at(16) };
        kdf.validate()?;
        Ok(Self {
            version,
            kind,
            kdf,
            salt: bytes[20..36].try_into().unwrap(),
            nonce: bytes[36..60].try_into().unwrap(),
            check: bytes[60..92].try_into().unwrap(),
        })
    }
}

/// Encrypts `payload` into a complete container with a fresh nonce.
pub fn seal(kind: Kind, key: &MasterKey, salt: [u8; SALT_LEN], kdf: KdfParams, payload: &[u8]) -> Result<Vec<u8>> {
    let header = Header { version: VERSION, kind, kdf, salt, nonce: random_bytes(), check: key.check() };
    let aad = header.encode();
    let ct = key.seal(&header.nonce, &aad, payload)?;
    let mut out = Vec::with_capacity(HEADER_LEN + ct.len());
    out.extend_from_slice(&aad);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Opens a container with a key that is already derived (an unlocked session).
pub fn open_with_key(bytes: &[u8], key: &MasterKey) -> Result<(Header, Zeroizing<Vec<u8>>)> {
    let header = Header::decode(bytes)?;
    if !key.matches(&header.check) {
        return Err(Error::WrongPassword);
    }
    let pt = key.open(&header.nonce, &bytes[..HEADER_LEN], &bytes[HEADER_LEN..])?;
    Ok((header, pt))
}

/// Derives the key from `password` and opens the container.
pub fn open(bytes: &[u8], password: &str) -> Result<(Header, MasterKey, Zeroizing<Vec<u8>>)> {
    let header = Header::decode(bytes)?;
    let key = MasterKey::derive(password, &header.salt, header.kdf)?;
    let (header, pt) = open_with_key(bytes, &key)?;
    Ok((header, key, pt))
}

/// Ensures a container is of the expected kind.
pub fn expect_kind(header: &Header, kind: Kind) -> Result<()> {
    if header.kind == kind { Ok(()) } else { Err(Error::WrongKind { expected: kind.name(), found: header.kind.name() }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed(pw: &str) -> Vec<u8> {
        let salt = random_bytes();
        let key = MasterKey::derive(pw, &salt, KdfParams::INSECURE_FAST).unwrap();
        seal(Kind::Vault, &key, salt, KdfParams::INSECURE_FAST, b"{\"hello\":1}").unwrap()
    }

    #[test]
    fn round_trip() {
        let bytes = sealed("pw");
        assert_eq!(&bytes[0..4], b"WARD");
        let (h, _key, pt) = open(&bytes, "pw").unwrap();
        assert_eq!(h.kind, Kind::Vault);
        assert_eq!(&*pt, b"{\"hello\":1}");
    }

    #[test]
    fn wrong_password_is_reported_as_such() {
        assert!(matches!(open(&sealed("pw"), "nope"), Err(Error::WrongPassword)));
    }

    #[test]
    fn any_tampered_byte_fails() {
        let bytes = sealed("pw");
        // Body bytes, nonce bytes and the KDF params are all authenticated.
        for i in [HEADER_LEN, bytes.len() - 1, 40, 7] {
            let mut t = bytes.clone();
            t[i] ^= 0x01;
            assert!(matches!(open(&t, "pw"), Err(Error::Tampered)), "byte {i}");
        }
        let mut t = bytes.clone();
        t[8] ^= 0x01; // memory cost: different key, so it reads as a wrong password
        assert!(open(&t, "pw").is_err());
    }

    #[test]
    fn structural_errors() {
        assert!(matches!(open(b"PK\x03\x04 not ours", "pw"), Err(Error::NotAWardFile)));
        let bytes = sealed("pw");
        assert!(matches!(open(&bytes[..50], "pw"), Err(Error::Truncated)));
        let mut v2 = bytes.clone();
        v2[4] = 9;
        assert!(matches!(open(&v2, "pw"), Err(Error::UnsupportedVersion(9))));
    }
}
