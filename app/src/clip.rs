//! Clipboard with automatic clearing.
//!
//! Secrets are copied with the platform's "don't keep in history" hint. After
//! the configured delay the clipboard is cleared, but only if it still holds
//! exactly what Wardlight put there: if the user copied something else in
//! the meantime, it's left alone.

use std::time::{Duration, Instant};

use wardlight_vault::Hidden;

pub struct Clip {
    board: Option<arboard::Clipboard>,
    pending: Option<Pending>,
}

struct Pending {
    value: Hidden,
    what: String,
    at: Instant,
    clear_after: Duration,
}

/// What the status bar shows about the clipboard.
pub struct ClipStatus {
    pub what: String,
    /// 1.0 just copied → 0.0 about to clear.
    pub remaining: f32,
    pub secs_left: u64,
}

impl Clip {
    pub fn new() -> Self {
        // Linux serves clipboard contents from this object, so keep one alive.
        Self { board: arboard::Clipboard::new().ok(), pending: None }
    }

    /// Copies `value`. `clear_after` of zero means "don't clear".
    pub fn copy(&mut self, value: &str, what: &str, clear_after: Duration) -> Result<(), String> {
        let board = match self.board.as_mut() {
            Some(b) => b,
            None => {
                self.board = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
                self.board.as_mut().unwrap()
            }
        };
        set_secret(board, value).map_err(|e| e.to_string())?;
        self.pending =
            (!clear_after.is_zero()).then(|| Pending { value: Hidden::new(value), what: what.to_owned(), at: Instant::now(), clear_after });
        Ok(())
    }

    /// Clears now if the time is up. Returns true when something changed.
    pub fn tick(&mut self) -> bool {
        let Some(p) = &self.pending else { return false };
        if p.at.elapsed() < p.clear_after {
            return false;
        }
        self.clear_if_ours();
        true
    }

    /// Clears the clipboard if it still holds our value (used on lock and quit).
    pub fn clear_if_ours(&mut self) {
        let Some(p) = self.pending.take() else { return };
        if let Some(board) = self.board.as_mut()
            && board.get_text().ok().as_deref() == Some(p.value.expose())
        {
            let _ = board.clear();
        }
    }

    pub fn status(&self) -> Option<ClipStatus> {
        let p = self.pending.as_ref()?;
        let left = p.clear_after.saturating_sub(p.at.elapsed());
        Some(ClipStatus {
            what: p.what.clone(),
            remaining: left.as_secs_f32() / p.clear_after.as_secs_f32(),
            secs_left: left.as_secs_f64().ceil() as u64,
        })
    }
}

#[cfg(target_os = "macos")]
fn set_secret(b: &mut arboard::Clipboard, v: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtApple;
    b.set().exclude_from_history().text(v)
}

#[cfg(target_os = "windows")]
fn set_secret(b: &mut arboard::Clipboard, v: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtWindows;
    b.set().exclude_from_history().text(v)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn set_secret(b: &mut arboard::Clipboard, v: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtLinux;
    b.set().exclude_from_history().text(v)
}
