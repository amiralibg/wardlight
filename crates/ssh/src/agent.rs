//! An SSH agent that serves the vault's keys.
//!
//! `ssh` (and `git`, `scp`, `rsync`…) talk to it over a Unix socket that
//! `~/.ssh/config` names with `IdentityAgent`. Private keys never touch the
//! disk: a client sends bytes to sign and gets a signature back.
//!
//! Every signature goes through [`Gate`], which the app implements with its
//! approval window. The agent works out what the person is being asked:
//!
//! * **who**: the app behind the client process ([`crate::peer`]);
//! * **where**: the server's host key, which OpenSSH 8.9+ sends with
//!   `session-bind@openssh.com`, matched against `known_hosts`;
//! * **what**: the signed bytes are an SSH sign-in (with its user name) or an
//!   `ssh-keygen -Y` signature (git commits).
//!
//! Only listing and signing are served. Adding or removing keys through the
//! protocol is refused: the vault is the one place keys come from.

use std::sync::Arc;

use ssh_key::private::KeypairData;
use ssh_key::{HashAlg, PrivateKey, PublicKey};
use wardlight_vault::Hidden;

use crate::{Error, Result};

// draft-miller-ssh-agent message numbers.
const FAILURE: u8 = 5;
const SUCCESS: u8 = 6;
const REQUEST_IDENTITIES: u8 = 11;
const IDENTITIES_ANSWER: u8 = 12;
const SIGN_REQUEST: u8 = 13;
const SIGN_RESPONSE: u8 = 14;
const EXTENSION: u8 = 27;

const RSA_SHA2_256: u32 = 2;
const RSA_SHA2_512: u32 = 4;

/// OpenSSH's own limit for one agent message.
const MAX_MESSAGE: usize = 256 * 1024;
const SESSION_BIND: &[u8] = b"session-bind@openssh.com";

/// A key the agent offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The public key in SSH wire format.
    pub blob: Vec<u8>,
    pub name: String,
}

/// What a client wants signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Signing in to a server as `user`.
    SignIn { user: String },
    /// An `ssh-keygen -Y sign` signature, e.g. `git` for commits and tags.
    Signature { namespace: String },
    /// Something the agent doesn't recognize.
    Unknown,
}

/// The app behind a connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    /// Shown to the person: `Ghostty`, `Zed`, `ssh`.
    pub app: String,
    /// What a remembered approval is tied to: the app's bundle or executable
    /// path and its process id, so quitting the app ends the approval.
    pub scope: String,
}

/// One request to sign, as the person should see it.
#[derive(Clone, Debug)]
pub struct Ask {
    pub blob: Vec<u8>,
    pub peer: Peer,
    pub purpose: Purpose,
    /// The server's host key (wire format), when the client bound the session.
    pub host_key: Option<Vec<u8>>,
    /// The connection is forwarded: a remote machine is asking.
    pub forwarded: bool,
}

/// What the app decides. Both calls may block while a window is up; each
/// connection has its own thread.
pub trait Gate: Send + Sync + 'static {
    /// The public keys to offer (may first ask for the vault to be unlocked).
    fn offers(&self, peer: &Peer) -> Vec<Offer>;
    /// The private key to sign with, or `None` to refuse.
    fn allow(&self, ask: &Ask) -> Option<Hidden>;
}

/// The wire-format blob of an `authorized_keys` line.
pub fn public_blob(openssh: &str) -> Result<Vec<u8>> {
    PublicKey::from_openssh(openssh.trim()).and_then(|k| k.to_bytes()).map_err(|e| Error::Key(e.to_string()))
}

// ---------------------------------------------------------------- wire format

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

fn put(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

/// What the bytes to sign are for. Anything that isn't exactly a sign-in
/// with this key, or an SSHSIG, is [`Purpose::Unknown`].
fn purpose(data: &[u8], blob: &[u8]) -> Purpose {
    if let Some(rest) = data.strip_prefix(b"SSHSIG") {
        return match Reader(rest).string().map(|n| String::from_utf8_lossy(n).into_owned()) {
            Some(namespace) => Purpose::Signature { namespace },
            None => Purpose::Unknown,
        };
    }
    sign_in_user(data, blob).map_or(Purpose::Unknown, |user| Purpose::SignIn { user })
}

/// RFC 4252 section 7: the user name in a `publickey` authentication request.
fn sign_in_user(data: &[u8], blob: &[u8]) -> Option<String> {
    let mut r = Reader(data);
    r.string()?; // session id
    if r.u8()? != 50 {
        return None;
    }
    let user = r.string()?;
    if r.string()? != b"ssh-connection" {
        return None;
    }
    let method = r.string()?;
    if method != b"publickey" && method != b"publickey-hostbound-v00@openssh.com" {
        return None;
    }
    if r.u8()? != 1 {
        return None;
    }
    r.string()?; // signature algorithm
    if r.string()? != blob {
        return None;
    }
    Some(String::from_utf8_lossy(user).into_owned())
}

/// Signs `data`, returning the signature in SSH wire format.
pub fn sign(private_openssh: &Hidden, data: &[u8], flags: u32) -> Result<Vec<u8>> {
    use rsa::signature::{SignatureEncoding, Signer};
    let err = |e: &dyn std::fmt::Display| Error::Key(e.to_string());
    let key = PrivateKey::from_openssh(private_openssh.expose()).map_err(|e| err(&e))?;
    let (name, sig): (String, Vec<u8>) = match key.key_data() {
        KeypairData::Rsa(k) => {
            let n = |m: &ssh_key::Mpint| m.as_positive_bytes().map(rsa::BigUint::from_bytes_be).ok_or_else(|| Error::Key("broken RSA key".into()));
            let rsa_key = rsa::RsaPrivateKey::from_components(
                n(&k.public.n)?,
                n(&k.public.e)?,
                n(&k.private.d)?,
                vec![n(&k.private.p)?, n(&k.private.q)?],
            )
            .map_err(|e| err(&e))?;
            if flags & RSA_SHA2_512 != 0 {
                ("rsa-sha2-512".into(), rsa::pkcs1v15::SigningKey::<rsa::sha2::Sha512>::new(rsa_key).try_sign(data).map_err(|e| err(&e))?.to_vec())
            } else if flags & RSA_SHA2_256 != 0 {
                ("rsa-sha2-256".into(), rsa::pkcs1v15::SigningKey::<rsa::sha2::Sha256>::new(rsa_key).try_sign(data).map_err(|e| err(&e))?.to_vec())
            } else {
                // Plain `ssh-rsa` means SHA-1, which servers stopped taking.
                return Err(Error::Key("SHA-1 RSA signatures aren't supported".into()));
            }
        }
        _ => {
            let s: ssh_key::Signature = key.try_sign(data).map_err(|e| err(&e))?;
            (s.algorithm().as_str().to_owned(), s.as_bytes().to_vec())
        }
    };
    let mut out = Vec::with_capacity(sig.len() + name.len() + 8);
    put(&mut out, name.as_bytes());
    put(&mut out, &sig);
    Ok(out)
}

/// `SHA256:…` of a wire-format public key.
pub fn fingerprint(blob: &[u8]) -> Option<String> {
    PublicKey::from_bytes(blob).ok().map(|k| k.fingerprint(HashAlg::Sha256).to_string())
}

// ------------------------------------------------------------- one connection

/// A client's connection: what it told us about its session so far.
struct Conversation {
    gate: Arc<dyn Gate>,
    peer: Peer,
    host_key: Option<Vec<u8>>,
    forwarded: bool,
}

impl Conversation {
    fn answer(&mut self, msg: &[u8]) -> Vec<u8> {
        self.try_answer(msg).unwrap_or_else(|| vec![FAILURE])
    }

    fn try_answer(&mut self, msg: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader(msg);
        match r.u8()? {
            REQUEST_IDENTITIES => {
                let offers = self.gate.offers(&self.peer);
                let mut out = vec![IDENTITIES_ANSWER];
                out.extend_from_slice(&(offers.len() as u32).to_be_bytes());
                for o in &offers {
                    put(&mut out, &o.blob);
                    put(&mut out, o.name.as_bytes());
                }
                Some(out)
            }
            SIGN_REQUEST => {
                let blob = r.string()?.to_vec();
                let data = r.string()?;
                let flags = r.u32()?;
                let ask = Ask {
                    purpose: purpose(data, &blob),
                    blob,
                    peer: self.peer.clone(),
                    host_key: self.host_key.clone(),
                    forwarded: self.forwarded,
                };
                let sig = sign(&self.gate.allow(&ask)?, data, flags).ok()?;
                let mut out = vec![SIGN_RESPONSE];
                put(&mut out, &sig);
                Some(out)
            }
            EXTENSION if r.string()? == SESSION_BIND => {
                let host_key = r.string()?;
                let session = r.string()?;
                let signature = r.string()?;
                let forwarding = r.u8()? != 0;
                // The server signs the session id with its host key, so a
                // client can't claim to be talking to another server.
                if !verify(host_key, session, signature) {
                    return None;
                }
                // Once bound for forwarding, everything after it comes from
                // the remote side.
                self.forwarded |= forwarding;
                self.host_key = Some(host_key.to_vec());
                Some(vec![SUCCESS])
            }
            _ => None,
        }
    }
}

fn verify(host_key: &[u8], data: &[u8], signature: &[u8]) -> bool {
    use rsa::signature::Verifier;
    let Ok(key) = PublicKey::from_bytes(host_key) else { return false };
    let Ok(sig) = ssh_key::Signature::try_from(signature) else { return false };
    key.key_data().verify(data, &sig).is_ok()
}

// --------------------------------------------------------------------- server

#[cfg(unix)]
mod server {
    use std::io::{Read, Write};
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{Conversation, FAILURE, Gate, MAX_MESSAGE};
    use crate::{Error, Result};

    /// A running agent. Dropping it stops listening and removes the socket.
    pub struct Server {
        path: PathBuf,
        stop: Arc<AtomicBool>,
    }

    impl Server {
        /// Listens on `path` (0600, in a folder only you can read). Takes over
        /// a socket left by a crash, but not one another process answers on.
        pub fn start(path: &Path, gate: Arc<dyn Gate>) -> Result<Self> {
            if let Some(dir) = path.parent()
                && !dir.exists()
            {
                std::fs::create_dir_all(dir)?;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
            if let Ok(m) = std::fs::symlink_metadata(path) {
                if !m.file_type().is_socket() {
                    return Err(Error::Key(format!("{} exists and isn't a socket", path.display())));
                }
                if UnixStream::connect(path).is_ok() {
                    return Err(Error::Key("another Wardlight is already serving your SSH keys".into()));
                }
                std::fs::remove_file(path)?;
            }
            let listener = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            std::thread::Builder::new().name("ssh-agent".into()).spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let gate = gate.clone();
                    let _ = std::thread::Builder::new().name("ssh-agent-client".into()).spawn(move || serve(stream, gate));
                }
            })?;
            Ok(Self { path: path.to_owned(), stop })
        }

        pub fn path(&self) -> &Path {
            &self.path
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

    fn serve(mut stream: UnixStream, gate: Arc<dyn Gate>) {
        // Only this user's processes, whatever the file modes say.
        let Some(peer) = crate::peer::of(&stream) else { return };
        let mut talk = Conversation { gate, peer, host_key: None, forwarded: false };
        loop {
            let mut len = [0u8; 4];
            if stream.read_exact(&mut len).is_err() {
                return;
            }
            let n = u32::from_be_bytes(len) as usize;
            if n == 0 || n > MAX_MESSAGE {
                return;
            }
            let mut msg = vec![0u8; n];
            if stream.read_exact(&mut msg).is_err() {
                return;
            }
            let answer = talk.answer(&msg);
            debug_assert!(!answer.is_empty() && (answer.len() > 1 || answer[0] <= 6 || answer[0] == FAILURE));
            let mut out = Vec::with_capacity(answer.len() + 4);
            super::put(&mut out, &answer);
            if stream.write_all(&out).is_err() {
                return;
            }
        }
    }
}

#[cfg(unix)]
pub use server::Server;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{self, Kind};

    fn sign_in(blob: &[u8], user: &str) -> Vec<u8> {
        let mut d = Vec::new();
        put(&mut d, b"session-id");
        d.push(50);
        put(&mut d, user.as_bytes());
        put(&mut d, b"ssh-connection");
        put(&mut d, b"publickey");
        d.push(1);
        put(&mut d, b"ssh-ed25519");
        put(&mut d, blob);
        d
    }

    #[test]
    fn reads_what_a_signature_is_for() {
        let blob = b"key-a".to_vec();
        assert_eq!(purpose(&sign_in(&blob, "deploy"), &blob), Purpose::SignIn { user: "deploy".into() });
        // The request names another key than the one asked to sign.
        assert_eq!(purpose(&sign_in(b"key-b", "deploy"), &blob), Purpose::Unknown);
        let mut git = b"SSHSIG".to_vec();
        put(&mut git, b"git");
        assert_eq!(purpose(&git, &blob), Purpose::Signature { namespace: "git".into() });
        assert_eq!(purpose(b"", &blob), Purpose::Unknown);
        assert_eq!(purpose(&[0xff; 40], &blob), Purpose::Unknown);
    }

    #[test]
    fn signatures_verify() {
        for (kind, flags, name) in [(Kind::Ed25519, 0, "ssh-ed25519"), (Kind::Rsa(2048), RSA_SHA2_256, "rsa-sha2-256"), (Kind::Rsa(2048), RSA_SHA2_512, "rsa-sha2-512")] {
            let k = keys::generate(kind, "t").unwrap();
            let sig = sign(&k.private_openssh, b"hello", flags).unwrap();
            assert_eq!(Reader(&sig).string().unwrap(), name.as_bytes());
            let blob = public_blob(&k.public_openssh).unwrap();
            assert!(verify(&blob, b"hello", &sig), "{name}");
            assert!(!verify(&blob, b"hellO", &sig), "{name}");
        }
        let rsa = keys::generate(Kind::Rsa(2048), "t").unwrap();
        assert!(sign(&rsa.private_openssh, b"x", 0).is_err(), "no SHA-1");
    }

    struct Fixed(Vec<Offer>, Option<Hidden>, std::sync::Mutex<Vec<Ask>>);
    impl Gate for Fixed {
        fn offers(&self, _: &Peer) -> Vec<Offer> {
            self.0.clone()
        }
        fn allow(&self, ask: &Ask) -> Option<Hidden> {
            self.2.lock().unwrap().push(ask.clone());
            self.1.clone()
        }
    }

    fn talk(gate: Arc<Fixed>) -> Conversation {
        Conversation { gate, peer: Peer::default(), host_key: None, forwarded: false }
    }

    #[test]
    fn refuses_what_it_does_not_serve() {
        let mut c = talk(Arc::new(Fixed(vec![], None, Default::default())));
        // Add, remove, lock, smartcard, constrained add, empty, truncated.
        for m in [&[17u8][..], &[18], &[19], &[22], &[20], &[25], &[], &[13, 0, 0], &[13, 0xff, 0xff, 0xff, 0xff]] {
            assert_eq!(c.answer(m), [FAILURE], "{m:?}");
        }
        let mut sign = vec![SIGN_REQUEST];
        put(&mut sign, b"blob");
        put(&mut sign, b"data");
        sign.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(c.answer(&sign), [FAILURE], "refused by the gate");
    }

    #[test]
    fn binds_only_with_a_valid_host_signature() {
        let gate = Arc::new(Fixed(vec![], None, Default::default()));
        let mut c = talk(gate.clone());
        let host = keys::generate(Kind::Ed25519, "host").unwrap();
        let blob = public_blob(&host.public_openssh).unwrap();
        let sig = sign(&host.private_openssh, b"session", 0).unwrap();
        let bind = |session: &[u8], fwd: u8| {
            let mut m = vec![EXTENSION];
            put(&mut m, SESSION_BIND);
            put(&mut m, &blob);
            put(&mut m, session);
            put(&mut m, &sig);
            m.push(fwd);
            m
        };
        assert_eq!(c.answer(&bind(b"another", 0)), [FAILURE]);
        assert!(c.host_key.is_none());
        assert_eq!(c.answer(&bind(b"session", 0)), [SUCCESS]);
        assert_eq!(c.host_key.as_deref(), Some(&blob[..]));
        assert!(!c.forwarded);
        assert_eq!(c.answer(&bind(b"session", 1)), [SUCCESS]);
        assert!(c.forwarded);
        // And it stays forwarded after a later plain bind.
        c.answer(&bind(b"session", 0));
        assert!(c.forwarded);
    }
}
