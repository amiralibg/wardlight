//! Wardlight in the browser, with no UI dependencies:
//!
//! * [`site`]: which saved logins belong to the page in front.
//! * [`wire`]: what the extension and the app say to each other.
//! * [`host`]: the helper a browser starts; it only carries messages.
//! * [`server`]: the app's end of the socket.
//! * [`trust`]: whether the process on that socket is our helper, started by
//!   a browser we know.
//! * [`setup`]: the browsers on this computer, and the files they need.
//!
//! ```text
//! page ── extension ──(native messaging)── helper ──(socket)── app ── vault
//! ```
//!
//! The extension never sees the vault. It says which page is in front; the
//! app decides what fits, and hands over one login after the person acts.

#[cfg(unix)]
pub mod host;
#[cfg(unix)]
pub mod server;
#[cfg(not(unix))]
#[path = "server_none.rs"]
pub mod server;
pub mod setup;
pub mod site;
#[cfg(unix)]
pub mod trust;
pub mod wire;
