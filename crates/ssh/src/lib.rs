//! Wardlight's SSH side, with no UI dependencies:
//!
//! * [`keys`]: generate ed25519 and RSA keys, import existing OpenSSH private
//!   keys (with a passphrase), export them encrypted with 0600 permissions.
//! * [`config`]: parse `~/.ssh/config`, import its hosts, and write a managed
//!   `# BEGIN wardlight` / `# END wardlight` block without touching anything else.
//! * [`diff`]: a line diff for the "write to config" preview.
//! * [`launch`]: build `ssh` commands and open them in the platform terminal.
//!
//! TODO(ssh-agent): load vault keys into a running ssh-agent (and remove them
//! on lock) instead of writing key files. Needs the agent protocol over
//! `$SSH_AUTH_SOCK` / the Windows named pipe; not implemented yet.

pub mod config;
pub mod diff;
pub mod keys;
pub mod launch;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Key(String),
    #[error("this key is protected by a passphrase")]
    NeedsPassphrase,
    #[error("wrong passphrase")]
    WrongPassphrase,
    #[error(
        "~/.ssh/config has a `# BEGIN wardlight` line without a matching `# END wardlight` (or the other way round); fix it by hand first"
    )]
    BrokenBlock,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
