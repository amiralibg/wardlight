//! `--demo`: a fake vault for screenshots and trying the app. Nothing here is
//! a real credential: the companies are fictional or generic, the passwords
//! are random, and the TOTP secrets are made-up base32.

use wardlight_vault::generator::{self, PasswordRules, Recipe};
use wardlight_vault::time::now_ms;
use wardlight_ssh::keys::{self as sshkeys, Kind};
use wardlight_vault::{Entry, Hidden, SshHost, Tunnel, Vault};

use crate::live::{Live, Reach, Status};

pub const PASSWORD: &str = "wardlight-demo";

const DAY: i64 = 86_400_000;

#[allow(clippy::too_many_arguments)]
fn entry(title: &str, user: &str, url: &str, folder: &str, tags: &[&str], totp: Option<&str>, fav: bool, age_days: i64) -> Entry {
    let mut e = Entry::new(title);
    e.username = user.into();
    e.url = url.into();
    e.folder = (!folder.is_empty()).then(|| folder.into());
    e.tags = tags.iter().map(|t| t.to_string()).collect();
    e.favorite = fav;
    e.password = generator::generate(&Recipe::Password(PasswordRules { length: 20, ..PasswordRules::default() }));
    if let Some(t) = totp {
        e.totp = Hidden::new(t);
    }
    e.created_at = now_ms() - age_days * DAY;
    e.updated_at = now_ms() - (age_days / 3) * DAY;
    e
}

pub fn vault() -> Vault {
    let mut entries = vec![
        entry("GitHub", "octo-dev", "https://github.com/login", "work", &["2fa", "work"], Some("JBSWY3DPEHPK3PXP"), true, 420),
        entry("Proton Mail", "sam@proton.me", "https://mail.proton.me", "personal", &["2fa", "email"], Some("KRUGS4ZANFZSAYJA"), true, 900),
        entry(
            "AWS root account",
            "ops@northwind.dev",
            "https://console.aws.amazon.com",
            "infra",
            &["2fa", "critical"],
            Some("MFRGGZDFMZTWQ2LK"),
            false,
            600,
        ),
        entry("Bank of Example", "sam.rivera", "https://bank.example", "finance", &["money"], None, false, 1200),
        entry("Figma", "sam@northwind.dev", "https://figma.com", "work", &["design"], None, false, 300),
        entry("Hetzner Cloud", "northwind-ops", "https://console.hetzner.cloud", "infra", &["2fa"], Some("GEZDGNBVGY3TQOJQ"), false, 500),
        entry("Linear", "sam@northwind.dev", "https://linear.app", "work", &[], None, false, 200),
        entry("Namecheap", "northwind", "https://namecheap.com", "infra", &["legacy"], None, false, 1500),
        entry("Office Wi-Fi", "northwind-5g", "", "work", &["shared"], None, false, 700),
        entry("Fastmail", "sam@fastmail.example", "https://fastmail.com", "personal", &["email"], None, false, 340),
        entry("Grafana Cloud", "ops@northwind.dev", "https://grafana.com", "infra", &["monitoring"], None, false, 150),
        entry("prod-db root", "postgres", "", "infra", &[], None, false, 260),
        entry("Steam", "samr_plays", "https://store.steampowered.com", "personal", &["games"], Some("ONSWG4TFOQ2DGNZW"), false, 2100),
    ];
    entries[0].notes = Hidden::new("Recovery codes are in the safe, envelope 3. Org owner for northwind and northwind-labs.");
    // Two entries share a password, so "reused" shows up.
    let shared = entries[7].password.clone();
    entries[8].password = shared;
    for (i, e) in entries.iter_mut().enumerate().take(3) {
        for n in 0..(3 - i) {
            e.remember(generator::generate(&Recipe::default()), e.created_at + (n as i64 + 1) * 40 * DAY);
        }
    }
    let host = |alias: &str, hostname: &str, user: &str, port: u16, jump: &str, tags: &[&str]| SshHost {
        alias: alias.into(),
        hostname: hostname.into(),
        user: user.into(),
        port,
        jump_host: jump.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..SshHost::default()
    };
    let key = |name: &str, kind: Kind, comment: &str, age_days: i64| {
        let mut k = sshkeys::to_vault(sshkeys::generate(kind, comment).expect("demo key"), name);
        k.created_at = now_ms() - age_days * DAY;
        k.updated_at = k.created_at;
        k
    };
    let ssh_keys = vec![
        key("deploy-2026", Kind::Ed25519, "deploy@northwind", 316),
        key("laptop", Kind::Ed25519, "sam@laptop", 540),
        key("github-signing", Kind::Ed25519, "sam@northwind.dev", 410),
        // 2048 keeps demo startup quick; the app generates 4096.
        key("legacy-nas", Kind::Rsa(2048), "admin@nas", 1300),
        key("ci-runner", Kind::Ed25519, "ci@northwind", 120),
    ];
    let mut ssh_hosts = vec![
        host("bastion", "bastion.northwind.dev", "sam", 2222, "", &["production"]),
        host("prod-api", "10.20.0.14", "deploy", 22, "bastion", &["production"]),
        host("prod-db", "10.20.0.31", "postgres", 22, "bastion", &["production"]),
        host("staging-web", "staging.northwind.dev", "deploy", 22, "", &["staging"]),
        host("staging-worker", "worker.northwind.dev", "deploy", 22, "", &["staging"]),
        host("nas", "192.168.1.20", "admin", 22, "", &["home"]),
        host("pi", "192.168.1.31", "pi", 22, "", &["home"]),
    ];
    for (h, k) in [(0, 0), (1, 0), (2, 0), (3, 1), (4, 1), (5, 3), (6, 1)] {
        ssh_hosts[h].key_id = Some(ssh_keys[k].id);
    }
    ssh_hosts[1].options = vec![("ServerAliveInterval".into(), "30".into())];
    let tunnel = |name: &str, local: u16, remote: u16| Tunnel { id: uuid::Uuid::new_v4(), name: name.into(), local_port: local, remote_host: "localhost".into(), remote_port: remote };
    ssh_hosts[2].tunnels = vec![tunnel("Postgres", 5433, 5432), tunnel("Grafana", 3000, 3000)];
    ssh_hosts[2].commands = vec!["docker compose ps".into(), "journalctl -u postgresql -f".into()];
    ssh_hosts[2].login_id = entries.iter().find(|e| e.title == "prod-db root").map(|e| e.id);
    Vault { entries, ssh_keys, ssh_hosts, folders: vec!["work".into(), "personal".into(), "finance".into(), "infra".into()], ..Vault::default() }
}

/// The demo's servers don't exist, so what they're up to is made up.
pub fn live() -> Live {
    let up = |ms| Status { reach: Some(Reach::Up(ms)), ..Status::default() };
    Live::pretending([
        ("bastion", Status { carrying: true, ..up(24) }),
        ("prod-api", Status::default()),
        ("prod-db", Status { session: Some(42 * 60), ..Status::default() }),
        ("staging-web", up(31)),
        ("staging-worker", Status { reach: Some(Reach::Down), ..Status::default() }),
        ("nas", up(2)),
        ("pi", up(4)),
    ])
}

/// A scratch `~/.ssh` for the demo: a config with some lines of your own, so
/// import and setting it up have something to show. Nothing here touches the real `~/.ssh`.
pub fn seed_ssh_dir(dir: &std::path::Path) {
    let config = dir.join("config");
    if config.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    let text = "\
# Personal defaults
Host *
    ServerAliveInterval 60
    AddKeysToAgent yes

Host github.com
    User git
    IdentityFile ~/.ssh/id_ed25519

Host pi
    HostName 192.168.1.40
    User pi
";
    let _ = std::fs::write(config, text);
}
