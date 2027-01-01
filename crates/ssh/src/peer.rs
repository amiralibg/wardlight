//! Which app is on the other end of the agent socket.
//!
//! `ssh` connects, but the person started it from Ghostty, Zed or a script.
//! Walking up the parent processes to the first app bundle (macOS) or the
//! topmost non-shell process finds the name they'd recognize.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::agent::Peer;

/// How far up the process tree to look.
const MAX_DEPTH: usize = 24;

/// The client behind `stream`, or `None` if it belongs to another user.
pub fn of(stream: &UnixStream) -> Option<Peer> {
    Some(describe(client(stream)?, sys::path, sys::parent))
}

/// The process behind `stream`, or `None` if it belongs to another user.
pub fn client(stream: &UnixStream) -> Option<i32> {
    let (pid, uid) = sys::credentials(stream)?;
    (uid == unsafe { libc::geteuid() }).then_some(pid)
}

/// A process's executable.
pub fn executable(pid: i32) -> Option<PathBuf> {
    sys::path(pid)
}

/// A process's parent.
pub fn parent(pid: i32) -> Option<i32> {
    sys::parent(pid)
}

/// Programs that only carry another program.
fn is_carrier(name: &str) -> bool {
    matches!(
        name,
        "ssh" | "scp" | "sftp" | "rsync" | "git" | "git-remote-https" | "ssh-add" | "ssh-keygen" | "login" | "sudo" | "env" | "sh" | "bash" | "zsh" | "fish" | "dash" | "nu" | "-zsh" | "-bash" | "-fish"
    )
}

fn describe(pid: i32, path: impl Fn(i32) -> Option<PathBuf>, parent: impl Fn(i32) -> Option<i32>) -> Peer {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut at = pid;
    let mut first: Option<(i32, PathBuf)> = None;
    let mut top: Option<(i32, PathBuf)> = None;
    for _ in 0..MAX_DEPTH {
        if at <= 1 {
            break;
        }
        if let Some(p) = path(at) {
            if let Some((bundle, app)) = bundle(&p) {
                return Peer { app, scope: format!("{}#{at}", bundle.display()) };
            }
            first.get_or_insert((at, p.clone()));
            if !is_carrier(&name(&p)) {
                top.get_or_insert((at, p));
            }
        }
        match parent(at) {
            Some(up) if up != at => at = up,
            _ => break,
        }
    }
    match top.or(first) {
        Some((pid, p)) => Peer { app: name(&p), scope: format!("{}#{pid}", p.display()) },
        None => Peer { app: "An unknown program".into(), scope: format!("pid#{pid}") },
    }
}

/// The outermost `Name.app` in a path: helpers nest their own bundles.
fn bundle(p: &Path) -> Option<(PathBuf, String)> {
    let mut acc = PathBuf::new();
    for c in p.components() {
        acc.push(c);
        if let Some(name) = c.as_os_str().to_str().and_then(|s| s.strip_suffix(".app")) {
            return Some((acc, name.to_owned()));
        }
    }
    None
}

#[cfg(target_os = "macos")]
mod sys {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    /// `struct proc_bsdshortinfo`: readable for other users' processes too,
    /// which matters because `login` runs as root between a terminal and its
    /// shell.
    #[repr(C)]
    struct ShortInfo {
        pid: u32,
        ppid: u32,
        pgid: u32,
        status: u32,
        comm: [u8; 16],
        flags: u32,
        ids: [u32; 6],
        reserved: u32,
    }
    const PROC_PIDT_SHORTBSDINFO: libc::c_int = 13;

    pub fn credentials(s: &UnixStream) -> Option<(i32, u32)> {
        let fd = s.as_raw_fd();
        let (mut uid, mut gid) = (0, 0);
        if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {
            return None;
        }
        let mut pid: libc::pid_t = 0;
        let mut len = size_of::<libc::pid_t>() as libc::socklen_t;
        let r = unsafe { libc::getsockopt(fd, libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &mut len) };
        (r == 0).then_some((pid, uid))
    }

    pub fn path(pid: i32) -> Option<PathBuf> {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        (n > 0).then(|| PathBuf::from(String::from_utf8_lossy(&buf[..n as usize]).into_owned()))
    }

    pub fn parent(pid: i32) -> Option<i32> {
        let mut info = std::mem::MaybeUninit::<ShortInfo>::zeroed();
        let size = size_of::<ShortInfo>() as libc::c_int;
        let n = unsafe { libc::proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
        (n == size).then(|| unsafe { info.assume_init() }.ppid as i32)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod sys {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    pub fn credentials(s: &UnixStream) -> Option<(i32, u32)> {
        let mut c = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut c).cast(), &mut len) };
        (r == 0).then_some((c.pid, c.uid))
    }

    pub fn path(pid: i32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .or_else(|| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| PathBuf::from(s.trim())))
    }

    pub fn parent(pid: i32) -> Option<i32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // `pid (comm) state ppid …`; comm may hold spaces and parentheses.
        stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(list: &[(i32, i32, &str)]) -> Peer {
        let l: Vec<(i32, i32, PathBuf)> = list.iter().map(|(a, b, p)| (*a, *b, PathBuf::from(p))).collect();
        describe(
            list[0].0,
            |pid| l.iter().find(|x| x.0 == pid).map(|x| x.2.clone()),
            |pid| l.iter().find(|x| x.0 == pid).map(|x| x.1),
        )
    }

    #[test]
    fn finds_the_app_behind_ssh() {
        let p = tree(&[
            (50, 40, "/usr/bin/ssh"),
            (40, 30, "/bin/zsh"),
            (30, 20, "/usr/bin/login"),
            (20, 1, "/Applications/Ghostty.app/Contents/MacOS/ghostty"),
        ]);
        assert_eq!(p.app, "Ghostty");
        assert_eq!(p.scope, "/Applications/Ghostty.app#20");
    }

    #[test]
    fn nested_helpers_show_the_outer_app() {
        let p = tree(&[(9, 8, "/usr/bin/ssh"), (8, 1, "/Applications/Code.app/Contents/Frameworks/Code Helper.app/Contents/MacOS/Code Helper")]);
        assert_eq!(p.app, "Code");
    }

    #[test]
    fn without_an_app_it_names_the_program_that_ran_ssh() {
        assert_eq!(tree(&[(9, 8, "/usr/bin/ssh"), (8, 7, "/bin/zsh"), (7, 1, "/opt/homebrew/bin/tmux")]).app, "tmux");
        assert_eq!(tree(&[(9, 8, "/usr/bin/ssh"), (8, 1, "/bin/zsh")]).app, "ssh");
    }

    #[test]
    fn a_real_socket_names_this_process() {
        let (a, _b) = UnixStream::pair().unwrap();
        let p = of(&a).expect("same user");
        assert!(!p.app.is_empty());
        // The walk reached at least our own parent.
        assert!(sys::parent(std::process::id() as i32).is_some_and(|p| p > 0));
    }
}
