//! Who is on the other end of the browser socket.
//!
//! Any program you run can open the socket, so being there proves nothing.
//! Before the app answers, three things have to hold:
//!
//! 1. the process is this same Wardlight executable, started as the helper;
//! 2. it was started for our extension, whose id the browser puts on its
//!    command line;
//! 3. its parent is a browser we know, running with its maker's signature.
//!
//! On top of that the person allows each browser once, which gives its
//! extension a token the vault recognizes ([`crate::wire::Tell::Welcome`]).
//! None of this stops malware that already runs as you from driving the
//! browser itself; it stops everything else from asking Wardlight directly.

use std::os::unix::net::UnixStream;

use wardlight_ssh::peer;

use crate::setup::{Browser, is_helper};

/// The browser behind a connection, and its process id.
pub fn browser(stream: &UnixStream) -> Option<(Browser, i32)> {
    let pid = peer::client(stream)?;
    let me = peer::executable(std::process::id() as i32)?;
    if peer::executable(pid)? != me || !is_helper(&arguments(pid)?) {
        return None;
    }
    let up = peer::parent(pid).filter(|p| *p > 1)?;
    let b = Browser::ALL.into_iter().find(|b| signed_as(up, *b))?;
    // Still the same parent: its id wasn't reused while we looked.
    (peer::parent(pid) == Some(up)).then_some((b, up))
}

/// A process's command line, without the program's name.
#[cfg(target_os = "macos")]
fn arguments(pid: i32) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let call = |buf: *mut libc::c_void, size: &mut libc::size_t, mib: &mut [i32; 3]| unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf, size, std::ptr::null_mut(), 0) };
    if call(std::ptr::null_mut(), &mut size, &mut mib) != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    if call(buf.as_mut_ptr().cast(), &mut size, &mut mib) != 0 {
        return None;
    }
    buf.truncate(size);
    parse_arguments(&buf)
}

/// `argc`, the executable's path, padding, then the arguments, each ending
/// in a NUL.
#[cfg(any(target_os = "macos", test))]
fn parse_arguments(buf: &[u8]) -> Option<Vec<String>> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    let rest = &buf[4..];
    let path = rest.iter().position(|b| *b == 0)?;
    let first = path + rest[path..].iter().position(|b| *b != 0)?;
    let args: Vec<String> = rest[first..].split(|b| *b == 0).take(argc.max(0) as usize).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    (args.len() == argc as usize).then(|| args.into_iter().skip(1).collect())
}

#[cfg(target_os = "macos")]
fn signed_as(pid: i32, b: Browser) -> bool {
    use security_framework::os::macos::code_signing::{Flags, GuestAttributes, SecCode, SecRequirement};
    let (bundle, team) = b.signer();
    let text = format!(r#"anchor apple generic and identifier "{bundle}" and certificate leaf[subject.OU] = "{team}""#);
    let Ok(want) = text.parse::<SecRequirement>() else { return false };
    let mut who = GuestAttributes::new();
    who.set_pid(pid);
    SecCode::copy_guest_with_attribues(None, &who, Flags::NONE).is_ok_and(|c| c.check_validity(Flags::NONE, &want).is_ok())
}

// Not served elsewhere yet: there's no signature to check on Linux.
#[cfg(not(target_os = "macos"))]
fn arguments(_: i32) -> Option<Vec<String>> {
    None
}
#[cfg(not(target_os = "macos"))]
fn signed_as(_: i32, _: Browser) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_opens_the_socket_is_not_a_browser() {
        // This test process is the same executable as itself, but no helper.
        let (a, _b) = UnixStream::pair().unwrap();
        assert!(browser(&a).is_none());
    }

    #[test]
    fn reads_a_command_line() {
        let mut b = 3i32.to_ne_bytes().to_vec();
        b.extend_from_slice(b"/bin/w\0\0\0\0w\0--one\0two words\0HOME=/x\0");
        assert_eq!(parse_arguments(&b).unwrap(), ["--one", "two words"]);
        assert!(parse_arguments(&b[..3]).is_none());
        assert!(parse_arguments(&9i32.to_ne_bytes()).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_our_own_command_line_and_signature() {
        let me = std::process::id() as i32;
        assert_eq!(arguments(me).unwrap(), std::env::args().skip(1).collect::<Vec<_>>());
        assert!(Browser::ALL.into_iter().all(|b| !signed_as(me, b)));
    }
}
