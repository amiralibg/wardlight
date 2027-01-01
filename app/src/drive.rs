//! `--demo --drive`: the demo, driven by lines on stdin instead of keys and
//! clicks, for end-to-end tests next to somebody who is using the computer.
//! Its windows open without taking the keyboard. Nothing here works outside
//! the demo.
//!
//! ```text
//! quick        open quick access over the browser in front
//! choose 0     Return on that row of it
//! allow, deny  answer the approval window
//! lock, unlock
//! show settings at 900   go to a page
//! set-up ardia, turn-off ardia
//! expect Title   as if its site had been opened from Wardlight
//! add Title|user|address
//! state        print what is on screen
//! ```

use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

static ON: AtomicBool = AtomicBool::new(false);

/// Leave the keyboard where it is.
pub fn quiet() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn start() -> UnboundedReceiver<String> {
    ON.store(true, Ordering::Relaxed);
    let (tx, rx) = unbounded();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.unbounded_send(line.trim().to_owned());
        }
    });
    rx
}
