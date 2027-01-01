//! The app's end: a Unix socket that only our own helpers get answers on.

use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::setup::Browser;
use crate::trust;
use crate::wire::{self, Said, Tell};

pub enum Event {
    Joined(Link),
    Said(u64, Said),
    Left(u64),
}

/// A connected extension: one per browser profile.
#[derive(Clone)]
pub struct Link {
    pub id: u64,
    pub browser: Browser,
    /// The browser's process.
    pub pid: i32,
    to: Arc<Mutex<UnixStream>>,
}

impl Link {
    /// Called from the UI thread, so it gives up quickly on a browser that
    /// stopped reading.
    pub fn tell(&self, t: &Tell) {
        let mut s = self.to.lock().unwrap_or_else(|e| e.into_inner());
        if wire::write(&mut *s, &t.to_bytes()).is_err() {
            // The reading side notices and says Left.
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Listening. Dropping it stops and removes the socket.
pub struct Server {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

type Check = dyn Fn(&UnixStream) -> Option<(Browser, i32)> + Send + Sync;

impl Server {
    /// Listens on `path` (0600). Events come on the connections' own threads.
    pub fn start(path: &Path, on: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, String> {
        Self::start_checking(path, Arc::new(trust::browser), Arc::new(on))
    }

    fn start_checking(path: &Path, check: Arc<Check>, on: Arc<dyn Fn(Event) + Send + Sync>) -> Result<Self, String> {
        if let Ok(m) = std::fs::symlink_metadata(path) {
            if !m.file_type().is_socket() {
                return Err(format!("{} exists and isn't a socket", path.display()));
            }
            if UnixStream::connect(path).is_ok() {
                return Err("another Wardlight is already serving your browsers".into());
            }
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let listener = UnixListener::bind(path).map_err(|e| e.to_string())?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let next = AtomicU64::new(1);
        std::thread::Builder::new()
            .name("browsers".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let (check, on, id) = (check.clone(), on.clone(), next.fetch_add(1, Ordering::Relaxed));
                    let _ = std::thread::Builder::new().name("browser".into()).spawn(move || serve(stream, id, &*check, &*on));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { path: path.to_owned(), stop })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the accept loop so it sees the flag.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

fn serve(mut stream: UnixStream, id: u64, check: &Check, on: &dyn Fn(Event)) {
    let Some((browser, pid)) = check(&stream) else { return };
    let Ok(to) = stream.try_clone() else { return };
    let _ = to.set_write_timeout(Some(Duration::from_millis(500)));
    let link = Link { id, browser, pid, to: Arc::new(Mutex::new(to)) };
    link.tell(&Tell::Hello);
    on(Event::Joined(link));
    while let Ok(Some(msg)) = wire::read(&mut stream) {
        // A newer extension may say things we don't know.
        if let Ok(said) = serde_json::from_slice::<Said>(&msg) {
            on(Event::Said(id, said));
        }
    }
    on(Event::Left(id));
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::wire::Status;

    fn start(trusted: bool) -> (tempfile::TempDir, PathBuf, Server, mpsc::Receiver<Event>) {
        let dir = tempfile::Builder::new().prefix("wl").tempdir_in("/tmp").unwrap();
        let path = dir.path().join("b.sock");
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let check: Arc<Check> = Arc::new(move |_| trusted.then_some((Browser::Ardia, 7)));
        let s = Server::start_checking(&path, check, Arc::new(move |e| drop(tx.lock().unwrap().send(e)))).unwrap();
        (dir, path, s, rx)
    }

    #[test]
    fn a_stranger_hears_nothing() {
        let (_d, path, _s, rx) = start(false);
        let mut c = UnixStream::connect(&path).unwrap();
        let _ = wire::write(&mut c, br#"{"say":"hello"}"#);
        assert!(!matches!(wire::read(&mut c), Ok(Some(_))));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn the_real_check_turns_this_test_away() {
        let dir = tempfile::Builder::new().prefix("wl").tempdir_in("/tmp").unwrap();
        let path = dir.path().join("b.sock");
        let _s = Server::start(&path, |_| panic!("nobody may join")).unwrap();
        let mut c = UnixStream::connect(&path).unwrap();
        assert!(!matches!(wire::read(&mut c), Ok(Some(_))));
    }

    #[test]
    fn a_conversation() {
        let (_d, path, s, rx) = start(true);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let mut c = UnixStream::connect(&path).unwrap();
        assert_eq!(wire::read(&mut c).unwrap().unwrap().as_slice(), br#"{"tell":"hello"}"#);
        let Event::Joined(link) = rx.recv().unwrap() else { panic!() };
        // Something from the future, then something we know.
        wire::write(&mut c, br#"{"say":"dance"}"#).unwrap();
        wire::write(&mut c, br#"{"say":"look","id":4,"form":{"url":"https://a.example/"}}"#).unwrap();
        assert!(matches!(rx.recv().unwrap(), Event::Said(i, Said::Look { id: 4, .. }) if i == link.id));
        link.tell(&Tell::Status { status: Status::Open });
        assert_eq!(wire::read(&mut c).unwrap().unwrap().as_slice(), br#"{"tell":"status","status":"open"}"#);
        drop(c);
        assert!(matches!(rx.recv().unwrap(), Event::Left(_)));
        assert!(Server::start(&path, |_| ()).is_err(), "one Wardlight at a time");
        drop(s);
        assert!(!path.exists());
    }
}
