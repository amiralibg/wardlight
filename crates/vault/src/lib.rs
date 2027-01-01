//! Wardlight's vault core.
//!
//! Everything here is plain Rust with no UI dependencies: the data model,
//! the encrypted container format, atomic persistence with rolling backups,
//! encrypted `.wardlight` backups and merging, Bitwarden/CSV import, TOTP,
//! the password generator and fuzzy search.
//!
//! Secrets live in [`Hidden`] (zeroized on drop, redacted in `Debug`) and the
//! derived key in [`crypto::MasterKey`] (zeroized on drop). The master password
//! itself is never stored.

pub mod backup;
pub mod container;
pub mod crypto;
mod error;
pub mod export;
pub mod generator;
pub mod import;
pub mod merge;
pub mod model;
pub mod search;
mod secret;
pub mod store;
pub mod time;
pub mod totp;

pub use crypto::{KdfParams, MasterKey};
pub use error::{Error, Result};
pub use model::{AgentRule, AllowedBrowser, Counts, Entry, PasswordChange, SshHost, SshKey, Tunnel, Vault};
pub use secret::Hidden;
pub use store::{Session, VaultFile};
