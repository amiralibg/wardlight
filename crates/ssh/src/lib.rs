//! Wardlight's SSH side, with no UI dependencies:
//!
//! * [`keys`]: generate ed25519 and RSA keys, import existing OpenSSH private
//!   keys (with a passphrase), export them encrypted with 0600 permissions.
//! * [`config`]: parse `~/.ssh/config`, import its hosts, and write a managed
//!   `# BEGIN wardlight` / `# END wardlight` block without touching anything else.
//! * [`diff`]: a line diff for the "write to config" preview.
//! * [`launch`]: build `ssh` commands and open them in the platform terminal.
//!
//! * [`agent`]: an SSH agent that serves the vault's keys over a socket, with
//!   the app approving each use (macOS and Linux).
//! * [`known_hosts`]: which server a host key belongs to.

pub mod agent;
pub mod config;
pub mod diff;
pub mod keys;
pub mod known_hosts;
pub mod launch;
#[cfg(unix)]
pub mod peer;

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
