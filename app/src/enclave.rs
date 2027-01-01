//! Touch ID unlock that the hardware enforces: the vault key sealed to this
//! Mac's Secure Enclave (native/enclave.swift). On other systems, and on Macs
//! without a sensor, `ready` is false and the keychain is used instead.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    /// The person dismissed the prompt.
    Cancelled,
    /// The fingerprints changed, or the file came from another Mac or is
    /// damaged. It's no use any more.
    Changed,
    Failed,
}

/// The sealed key's file, next to the vault.
pub fn file(vault: &Path) -> PathBuf {
    let mut p = vault.as_os_str().to_owned();
    p.push(".touchid");
    PathBuf::from(p)
}

pub fn ready() -> bool {
    imp::ready()
}

/// Seals `key` for `vault`, replacing an older one. Doesn't prompt.
pub fn store(vault: &Path, key: &[u8]) -> Result<(), String> {
    let sealed = imp::seal(key, true).ok_or("the Secure Enclave refused the key")?;
    let path = file(vault);
    wardlight_vault::store::write_atomic(&path, &sealed).map_err(|e| e.to_string())
}

pub fn stored(vault: &Path) -> bool {
    file(vault).exists()
}

pub fn forget(vault: &Path) {
    let _ = std::fs::remove_file(file(vault));
}

/// Asks for a fingerprint, then returns the key. Blocks.
pub fn load(vault: &Path, reason: &str) -> Result<Zeroizing<Vec<u8>>, Denied> {
    let sealed = std::fs::read(file(vault)).map_err(|_| Denied::Failed)?;
    imp::open(&sealed, reason, true)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CString, c_char};

    use zeroize::Zeroizing;

    use super::Denied;

    unsafe extern "C" {
        fn ward_enclave_ready() -> i32;
        fn ward_enclave_seal(bytes: *const u8, len: isize, gated: i32, out: *mut u8, cap: isize) -> isize;
        fn ward_enclave_open(bytes: *const u8, len: isize, gated: i32, reason: *const c_char, out: *mut u8, cap: isize) -> isize;
    }

    pub fn ready() -> bool {
        unsafe { ward_enclave_ready() == 1 }
    }

    pub fn seal(key: &[u8], gated: bool) -> Option<Vec<u8>> {
        let mut out = vec![0u8; key.len() + 4096];
        let n = unsafe { ward_enclave_seal(key.as_ptr(), key.len() as isize, gated.into(), out.as_mut_ptr(), out.len() as isize) };
        out.truncate(usize::try_from(n).ok()?);
        Some(out)
    }

    pub fn open(sealed: &[u8], reason: &str, gated: bool) -> Result<Zeroizing<Vec<u8>>, Denied> {
        let reason = CString::new(reason).unwrap_or_default();
        let mut out = Zeroizing::new(vec![0u8; sealed.len()]);
        let n = unsafe { ward_enclave_open(sealed.as_ptr(), sealed.len() as isize, gated.into(), reason.as_ptr(), out.as_mut_ptr(), out.len() as isize) };
        match n {
            0.. => {
                out.truncate(n as usize);
                Ok(out)
            }
            -2 => Err(Denied::Cancelled),
            -3 => Err(Denied::Changed),
            _ => Err(Denied::Failed),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Without the fingerprint gate, which a test can't pass.
        #[test]
        fn seals_to_this_macs_enclave() {
            let key = [7u8; 48];
            let Some(sealed) = seal(&key, false) else {
                eprintln!("skipped: no Secure Enclave");
                return;
            };
            assert!(!sealed.windows(16).any(|w| w == &key[..16]), "the key isn't in the file");
            assert_eq!(open(&sealed, "", false).unwrap().as_slice(), key);
            assert_ne!(seal(&key, false).unwrap(), sealed, "fresh keys each time");
            // Damage anywhere is noticed before CryptoKit sees it.
            for i in [0, 1, 40, sealed.len() / 2, sealed.len() - 40, sealed.len() - 1] {
                let mut bad = sealed.clone();
                bad[i] ^= 1;
                assert_eq!(open(&bad, "", false).unwrap_err(), Denied::Changed, "byte {i}");
            }
            for n in [0, 1, 33, 50, sealed.len() - 1] {
                assert_eq!(open(&sealed[..n], "", false).unwrap_err(), Denied::Changed, "{n} bytes");
            }
        }

        #[test]
        fn sealing_for_touch_id_does_not_prompt() {
            if ready() {
                assert!(seal(&[1; 32], true).is_some());
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use zeroize::Zeroizing;

    use super::Denied;

    pub fn ready() -> bool {
        false
    }
    pub fn seal(_: &[u8], _: bool) -> Option<Vec<u8>> {
        None
    }
    pub fn open(_: &[u8], _: &str, _: bool) -> Result<Zeroizing<Vec<u8>>, Denied> {
        Err(Denied::Failed)
    }
}
