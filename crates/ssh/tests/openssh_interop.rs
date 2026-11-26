//! Round trips with the real `ssh-keygen`. Skipped when it isn't installed.

use std::process::Command;

use wardlight_ssh::keys::{self, Kind};

fn have_ssh_keygen() -> bool {
    Command::new("ssh-keygen").arg("-?").output().is_ok()
}

#[test]
fn imports_a_key_made_by_ssh_keygen() {
    if !have_ssh_keygen() {
        eprintln!("ssh-keygen not found; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("id_test");
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "s3cret pass", "-C", "made-by-openssh", "-f"])
        .arg(&path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let text = std::fs::read_to_string(&path).unwrap();
    let kp = keys::import(&text, Some("s3cret pass")).unwrap();
    let out = Command::new("ssh-keygen").args(["-l", "-E", "sha256", "-f"]).arg(path.with_extension("pub")).output().unwrap();
    let theirs = String::from_utf8_lossy(&out.stdout);
    assert!(theirs.contains(&kp.fingerprint), "fingerprints differ: ours {} vs {}", kp.fingerprint, theirs);
    assert_eq!(kp.comment, "made-by-openssh");
}

#[test]
fn ssh_keygen_reads_our_encrypted_export() {
    if !have_ssh_keygen() {
        eprintln!("ssh-keygen not found; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wardlight_key");
    let kp = keys::generate(Kind::Ed25519, "from-wardlight").unwrap();
    let enc = keys::export_private(&kp.private_openssh, "export pass").unwrap();
    keys::write_key_files(&path, &enc, &kp.public_openssh, false).unwrap();
    let out = Command::new("ssh-keygen").args(["-y", "-P", "export pass", "-f"]).arg(&path).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let derived = String::from_utf8_lossy(&out.stdout);
    let ours_body = kp.public_openssh.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    assert!(derived.starts_with(&ours_body));
    let wrong = Command::new("ssh-keygen").args(["-y", "-P", "nope", "-f"]).arg(&path).output().unwrap();
    assert!(!wrong.status.success());
}
