//! The helper a browser starts for the extension: `wardlight` itself, told
//! apart by its arguments. It carries frames between the browser (stdin and
//! stdout) and the app (the socket) and understands none of them.
//!
//! The browser keeps it for as long as the extension runs, so when Wardlight
//! isn't open it waits for it, and the extension finds out by itself.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::wire::{self, Status, Tell};

const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Runs until the browser lets go. Returns the exit code.
pub fn run(socket: &Path) -> i32 {
    // Where messages from the browser go right now, if anywhere.
    let app: Arc<Mutex<Option<UnixStream>>> = Arc::default();
    let to_app = app.clone();
    std::thread::spawn(move || {
        let mut browser = io::stdin().lock();
        while let Ok(Some(msg)) = wire::read(&mut browser) {
            let mut to = to_app.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = to.as_mut()
                && wire::write(s, &msg).is_err()
            {
                *to = None;
            }
        }
        // The browser quit, or dropped the extension.
        std::process::exit(0);
    });
    let mut told = false;
    loop {
        if let Ok(mut s) = UnixStream::connect(socket) {
            if let Ok(w) = s.try_clone() {
                *app.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
                while let Ok(Some(msg)) = wire::read(&mut s) {
                    told = false;
                    if out(&msg).is_err() {
                        return 0;
                    }
                }
            }
            *app.lock().unwrap_or_else(|e| e.into_inner()) = None;
            // Updated while we ran? Let the browser start the new one.
            if replaced() {
                return 0;
            }
        }
        if !told && out(&Tell::Status { status: Status::Closed }.to_bytes()).is_err() {
            return 0;
        }
        told = true;
        std::thread::sleep(LOOK_AGAIN);
    }
}

fn out(msg: &[u8]) -> io::Result<()> {
    let mut o = io::stdout().lock();
    wire::write(&mut o, msg)?;
    o.flush()
}

/// Is the file we were started from gone, or another one now?
fn replaced() -> bool {
    use std::os::unix::fs::MetadataExt;
    use std::sync::OnceLock;
    static FIRST: OnceLock<Option<(u64, u64)>> = OnceLock::new();
    let now = std::env::current_exe().and_then(std::fs::metadata).ok().map(|m| (m.dev(), m.ino()));
    now.is_none() || *FIRST.get_or_init(|| now) != now
}
