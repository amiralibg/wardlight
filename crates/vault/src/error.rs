use std::io;

/// Everything that can go wrong opening, saving or importing a vault.
///
/// Messages never contain secret material.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this is not a Wardlight file")]
    NotAWardFile,
    #[error("this file was written by a newer Wardlight (format version {0})")]
    UnsupportedVersion(u16),
    #[error("expected a {expected} file but this is a {found} file")]
    WrongKind { expected: &'static str, found: &'static str },
    #[error("the file is truncated")]
    Truncated,
    #[error("the file asks for key derivation settings Wardlight won't use")]
    BadKdfParams,
    #[error("wrong password")]
    WrongPassword,
    #[error("the file has been modified or damaged and can't be decrypted")]
    Tampered,
    #[error("a vault already exists at this location")]
    AlreadyExists,
    #[error("key derivation failed: {0}")]
    Kdf(String),
    #[error("the decrypted contents are not valid: {0}")]
    Format(String),
    #[error("import failed: {0}")]
    Import(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
