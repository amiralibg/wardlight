//! End-to-end tests of the vault file and backups on a real filesystem.

use wardlight_vault::backup;
use wardlight_vault::container::{HEADER_LEN, Kind};
use wardlight_vault::merge::{self, Side};
use wardlight_vault::{Entry, Error, KdfParams, SshHost, Vault, VaultFile};

const KDF: KdfParams = KdfParams::INSECURE_FAST;

fn sample() -> Vault {
    let mut e = Entry::new("GitHub");
    e.username = "octo".into();
    e.password = "gh-pass-1".into();
    e.totp = "JBSWY3DPEHPK3PXP".into();
    let h = SshHost { alias: "prod".into(), hostname: "10.0.0.5".into(), user: "deploy".into(), ..SshHost::default() };
    Vault { entries: vec![e], ssh_hosts: vec![h], folders: vec!["Work".into()], ..Vault::default() }
}

#[test]
fn create_unlock_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    let v = sample();
    file.create("master pw", KDF, &v).unwrap();
    assert!(matches!(file.create("master pw", KDF, &v), Err(Error::AlreadyExists)));

    let (back, session) = file.unlock("master pw").unwrap();
    assert_eq!(back, v);
    assert_eq!(session.kdf(), KDF);

    let raw = std::fs::read(file.path()).unwrap();
    assert_eq!(&raw[..4], b"WARD");
    assert!(!String::from_utf8_lossy(&raw).contains("gh-pass-1"), "plaintext must not hit disk");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(file.path()).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn wrong_password_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    file.create("right", KDF, &sample()).unwrap();
    let err = file.unlock("wrong").unwrap_err();
    assert!(matches!(err, Error::WrongPassword));
    assert_eq!(err.to_string(), "wrong password");
}

#[test]
fn tampered_file_fails_aead() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    file.create("pw", KDF, &sample()).unwrap();
    let mut bytes = std::fs::read(file.path()).unwrap();
    let mid = HEADER_LEN + (bytes.len() - HEADER_LEN) / 2;
    bytes[mid] ^= 0x80;
    std::fs::write(file.path(), &bytes).unwrap();
    assert!(matches!(file.unlock("pw"), Err(Error::Tampered)));
}

#[test]
fn saves_keep_three_rolling_backups() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    let mut v = sample();
    let session = file.create("pw", KDF, &v).unwrap();
    for i in 0..5 {
        v.entries[0].title = format!("rev {i}");
        file.save(&session, &v).unwrap();
    }
    assert!(file.backup_path(1).exists() && file.backup_path(2).exists() && file.backup_path(3).exists());
    assert!(!file.backup_path(4).exists());
    // .bak1 is the previous save, and still opens with the master password.
    let bak = VaultFile::new(file.backup_path(1));
    assert_eq!(bak.unlock("pw").unwrap().0.entries[0].title, "rev 3");
    assert_eq!(VaultFile::new(file.backup_path(3)).unlock("pw").unwrap().0.entries[0].title, "rev 1");
    // No temp files left behind.
    let names: Vec<String> =
        std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn keychain_key_unlocks_and_password_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    let v = sample();
    let session = file.create("old", KDF, &v).unwrap();
    let raw = session.key().to_raw();
    assert_eq!(file.unlock_with_key(&raw).unwrap().0, v);

    file.change_password(&v, "new", KDF).unwrap();
    assert!(matches!(file.unlock("old"), Err(Error::WrongPassword)));
    assert!(matches!(file.unlock_with_key(&raw), Err(Error::WrongPassword)), "a stale keychain key must not unlock");
    assert_eq!(file.unlock("new").unwrap().0, v);
}

#[test]
fn backup_export_import_and_merge() {
    let v = sample();
    let bytes = backup::export(&v, "backup pw", KDF, "0.1.0").unwrap();
    assert!(matches!(backup::open(&bytes, "master pw"), Err(Error::WrongPassword)));
    let payload = backup::open(&bytes, "backup pw").unwrap();
    assert_eq!(payload.vault, v);
    assert_eq!(payload.manifest.app_version, "0.1.0");
    assert_eq!(payload.manifest.counts.entries, 1);
    assert_eq!(payload.manifest.counts.ssh_hosts, 1);

    // Into a fresh vault: everything is new.
    let mut fresh = Vault::default();
    let plan = merge::preview(&fresh, &payload.vault);
    assert_eq!((plan.total().new, plan.total().changed, plan.total().identical), (2, 0, 0));
    merge::merge(&mut fresh, &payload.vault);
    assert_eq!(fresh.counts(), v.counts());

    // Edit locally, then import the older backup again: local edit wins and is reported.
    fresh.entries[0].set_password("gh-pass-2".into());
    let plan = merge::merge(&mut fresh, &payload.vault);
    assert_eq!(plan.entries.changed, 1);
    assert_eq!(plan.conflicts[0].winner, Side::Local);
    assert_eq!(fresh.entries[0].password.expose(), "gh-pass-2");
    assert_eq!(plan.ssh_hosts.identical, 1);
}

#[test]
fn backup_rejects_tampering_and_accepts_vault_files() {
    let v = sample();
    let mut bytes = backup::export(&v, "pw", KDF, "0.1.0").unwrap();
    let n = bytes.len();
    bytes[n - 3] ^= 1;
    assert!(matches!(backup::open(&bytes, "pw"), Err(Error::Tampered)));

    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    file.create("pw", KDF, &v).unwrap();
    let restored = backup::open(&std::fs::read(file.path()).unwrap(), "pw").unwrap();
    assert_eq!(restored.vault, v);
}

#[test]
fn auto_backups_rotate_and_open_with_master_password() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    let v = sample();
    let session = file.create("master", KDF, &v).unwrap();
    let out = dir.path().join("backups");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("my-notes.txt"), "not ours").unwrap();
    for _ in 0..5 {
        backup::auto_backup(&out, &v, &session, "0.1.0", 3).unwrap();
    }
    let list = backup::list_auto_backups(&out).unwrap();
    assert_eq!(list.len(), 3);
    assert!(out.join("my-notes.txt").exists(), "foreign files are never pruned");
    let bytes = std::fs::read(list.last().unwrap()).unwrap();
    assert_eq!(bytes[6], Kind::Backup as u8);
    assert_eq!(backup::open(&bytes, "master").unwrap().vault, v);
}

#[test]
fn backups_open_with_the_unlocked_session() {
    let dir = tempfile::tempdir().unwrap();
    let file = VaultFile::new(dir.path().join("vault.ward"));
    let v = sample();
    let session = file.create("master", KDF, &v).unwrap();
    let ours = backup::export_with_session(&v, &session, "0.0.2").unwrap();
    assert!(backup::is_container(&ours));
    assert_eq!(backup::open_with_session(&ours, &session).unwrap().vault, v);
    // A backup with its own password doesn't open with the session key.
    let other = backup::export(&v, "a different backup password", KDF, "0.0.2").unwrap();
    assert!(matches!(backup::open_with_session(&other, &session), Err(Error::WrongPassword)));
    assert!(!backup::is_container(b"url,username,password\n"));
}
