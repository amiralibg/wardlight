//! "Remember on this device": the derived vault key (never the master
//! password) in the OS keychain: macOS Keychain, Windows Credential Manager,
//! or the Secret Service on Linux.

use std::path::Path;

const SERVICE: &str = "Wardlight";

fn entry(vault: &Path) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("vault:{}", vault.display()))
}

pub fn store(vault: &Path, raw_key: &[u8]) -> Result<(), String> {
    entry(vault).and_then(|e| e.set_secret(raw_key)).map_err(|e| e.to_string())
}

pub fn load(vault: &Path) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    entry(vault).and_then(|e| e.get_secret()).ok().map(zeroize::Zeroizing::new)
}

pub fn forget(vault: &Path) {
    if let Ok(e) = entry(vault) {
        let _ = e.delete_credential();
    }
}
