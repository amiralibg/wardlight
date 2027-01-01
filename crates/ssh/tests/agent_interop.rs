//! The agent against real OpenSSH programs: a private `sshd` on a random
//! port, `ssh` signing in through it, and `ssh-keygen -Y` signatures.
//! Skipped when the programs aren't installed.
#![cfg(unix)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wardlight_ssh::agent::{self, Ask, Gate, Offer, Peer, Purpose, Server};
use wardlight_ssh::keys::{self, KeyPair, Kind};
use wardlight_ssh::known_hosts;
use wardlight_vault::Hidden;

struct Keys {
    keys: Vec<(KeyPair, String)>,
    asked: Mutex<Vec<Ask>>,
    allow: Mutex<bool>,
}

impl Gate for Keys {
    fn offers(&self, _: &Peer) -> Vec<Offer> {
        self.keys.iter().map(|(k, n)| Offer { blob: agent::public_blob(&k.public_openssh).unwrap(), name: n.clone() }).collect()
    }
    fn allow(&self, ask: &Ask) -> Option<Hidden> {
        self.asked.lock().unwrap().push(ask.clone());
        if !*self.allow.lock().unwrap() {
            return None;
        }
        self.keys.iter().find(|(k, _)| agent::public_blob(&k.public_openssh).unwrap() == ask.blob).map(|(k, _)| k.private_openssh.clone())
    }
}

fn gate() -> Arc<Keys> {
    Arc::new(Keys {
        keys: vec![(keys::generate(Kind::Ed25519, "deploy").unwrap(), "deploy".into()), (keys::generate(Kind::Rsa(2048), "old").unwrap(), "old".into())],
        asked: Default::default(),
        allow: Mutex::new(true),
    })
}

/// Socket paths are limited to about 100 bytes, so not under target/.
fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("wl").tempdir_in("/tmp").unwrap()
}

struct Sshd(Child);
impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn sshd(dir: &Path, authorized: &str) -> Option<(Sshd, u16)> {
    let bin = ["/usr/sbin/sshd", "/usr/bin/sshd"].into_iter().map(PathBuf::from).find(|p| p.exists())?;
    let host = keys::generate(Kind::Ed25519, "host").unwrap();
    keys::write_key_files(&dir.join("host"), &host.private_openssh, &host.public_openssh, true).unwrap();
    std::fs::write(dir.join("authorized"), authorized).unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(
        dir.join("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host\nAuthorizedKeysFile {d}/authorized\nPidFile none\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n",
            d = dir.display()
        ),
    )
    .unwrap();
    let child = Command::new(bin).arg("-D").arg("-e").arg("-f").arg(dir.join("sshd_config")).stderr(Stdio::null()).spawn().ok()?;
    let child = Sshd(child);
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some((child, port));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[test]
fn ssh_signs_in_with_vault_keys() {
    let g = gate();
    let dir = scratch();
    for i in 0..g.keys.len() {
        let only = dir.path().join(format!("{i}"));
        std::fs::create_dir(&only).unwrap();
        let Some((_sshd, port)) = sshd(&only, &g.keys[i].0.public_openssh) else {
            eprintln!("skipped: no usable sshd");
            return;
        };
        let sock = only.join("a.sock");
        let _server = Server::start(&sock, g.clone()).unwrap();
        let public = only.join("key.pub");
        std::fs::write(&public, &g.keys[i].0.public_openssh).unwrap();
        let known = only.join("known_hosts");
        let ssh = || {
            Command::new("ssh")
                .args(["-F", "none", "-p", &port.to_string(), "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", "BatchMode=yes"])
                .arg("-o")
                .arg(format!("UserKnownHostsFile={}", known.display()))
                .arg("-o")
                .arg(format!("IdentityAgent={}", sock.display()))
                .arg("-i")
                .arg(&public)
                .args(["127.0.0.1", "echo signed-in"])
                .output()
                .unwrap()
        };
        *g.allow.lock().unwrap() = true;
        g.asked.lock().unwrap().clear();
        let out = ssh();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "signed-in");
        let asked = g.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        let me = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
        assert_eq!(asked[0].purpose, Purpose::SignIn { user: me.trim().into() });
        assert!(!asked[0].forwarded);
        // The prompt can name the server.
        let text = std::fs::read_to_string(&known).unwrap();
        assert!(known_hosts::has(&text, asked[0].host_key.as_ref().expect("session-bind"), "127.0.0.1", port));
        // Refused: ssh gets no signature and can't sign in.
        *g.allow.lock().unwrap() = false;
        assert!(!ssh().status.success());
    }
}

#[test]
fn lists_keys_and_signs_like_git() {
    let g = gate();
    let dir = scratch();
    let sock = dir.path().join("a.sock");
    let server = Server::start(&sock, g.clone()).unwrap();
    let Ok(list) = Command::new("ssh-add").arg("-l").env("SSH_AUTH_SOCK", &sock).output() else { return };
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    for (k, n) in &g.keys {
        assert!(list.contains(&k.fingerprint) && list.contains(n.as_str()), "{list}");
    }
    // Keys come from the vault only.
    let out = Command::new("ssh-add").arg("-D").env("SSH_AUTH_SOCK", &sock).output().unwrap();
    assert!(!out.status.success());
    // What `git commit -S` with gpg.format=ssh runs.
    let public = dir.path().join("key.pub");
    std::fs::write(&public, &g.keys[0].0.public_openssh).unwrap();
    let message = dir.path().join("commit");
    std::fs::write(&message, "tree 1234\n\nA commit\n").unwrap();
    let out = Command::new("ssh-keygen").args(["-Y", "sign", "-n", "git", "-f"]).arg(&public).arg(&message).env("SSH_AUTH_SOCK", &sock).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(g.asked.lock().unwrap()[0].purpose, Purpose::Signature { namespace: "git".into() });
    let out = Command::new("ssh-keygen").args(["-Y", "check-novalidate", "-n", "git", "-s"]).arg(dir.path().join("commit.sig")).stdin(std::fs::File::open(&message).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // A second Wardlight doesn't steal the socket; stopping removes it, and a
    // stale file is replaced.
    assert!(Server::start(&sock, g.clone()).is_err());
    drop(server);
    assert!(!sock.exists());
    drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());
    assert!(sock.exists());
    let _again = Server::start(&sock, g).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777, 0o600);
}
