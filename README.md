<p align="center">
  <img src="assets/icon/macos/Wardlight.iconset/icon_256x256.png" width="128" height="128" alt="">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
    <img src="assets/brand/wordmark.svg" width="260" alt="Wardlight">
  </picture>
</p>

<p align="center">
  Passwords, one-time codes and SSH keys in one encrypted vault.<br>
  A native desktop app for macOS, Windows and Linux.
</p>

<p align="center">
  <a href="https://github.com/amiralibg/wardlight/releases/latest">Download</a> ·
  <a href="#install">Install</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#the-vault-file">Vault format</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/passwords-dark.png">
  <img src="docs/screenshots/passwords-light.png" alt="The Passwords screen: a list of logins on the left, GitHub's details on the right with its one-time code counting down">
</picture>

> **Early preview (0.0.x).** Everything below works, but Wardlight is new and
> hasn't had a security review. Keep your current password manager alongside
> it for a while. See [Status](#status).

## What it does

- **Logins** with folders, tags, favorites, search and password history, with
  the one-time code front and center. Weak and reused passwords are listed
  under Health. Site marks ship with the app, so it never contacts a site for
  an icon.
- **SSH without key files.** Wardlight is an SSH agent: `ssh`, `git`, `scp`
  and the rest get signatures from the keys in your vault, and the keys never
  touch the disk. The first time an app uses a key, Wardlight says which app,
  which key and which server, and asks (with Touch ID if you like). Each key
  can ask once per app, every time, or never.
- **Servers** as a map you can read at a glance: who answers, what you're
  connected to, and what goes through which jump host. Connect in Ghostty,
  iTerm or Terminal, switch on tunnels, run saved commands, and keep the sudo
  password one click away. Once set up, your `~/.ssh/config` follows the
  vault, so `ssh prod-db` works in any terminal.
- **Quick access** (macOS): `⇧⌘ Space` from any app, type a few letters, and
  Return copies the password or connects to the server.
- **SSH keys**: generate ed25519 or RSA 4096, or import OpenSSH keys you
  already have. Export one encrypted with a passphrase when you must.
- **Backups**: scheduled encrypted backups with a timeline, encrypted exports
  (with your master password or one of their own), and imports from a backup,
  Bitwarden or any CSV with a review of what's new, changed and identical
  before anything is written. Drop a file on the window to start.
- **Keyboard first**: every action shows its key, and `⌘K` finds anything.
- **Careful with secrets**: copied passwords clear from the clipboard after
  30 seconds (only if they're still what Wardlight put there), the vault locks
  after 10 idle minutes and when the computer sleeps, and private keys never
  touch the disk unless you export them. On a Mac, Touch ID unlock is enforced
  by the Secure Enclave: the saved vault key can't be opened without your
  finger. Windows Hello and fingerprint readers (fprintd) work too.
- **Translucent window** (Settings → Appearance): the desktop shows through
  the sidebar and lists, blurred, like a native Mac app. Acrylic on Windows,
  compositor blur on Linux.

<table>
  <tr>
    <td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/ssh-keys-dark.png"><img src="docs/screenshots/ssh-keys-light.png" alt="SSH Keys: a list of keys with fingerprints, and one key's public key and the hosts that use it"></picture></td>
    <td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/ssh-hosts-dark.png"><img src="docs/screenshots/ssh-hosts-light.png" alt="SSH Hosts: hosts marked new or edited, and one host's details with its ssh command"></picture></td>
  </tr>
  <tr>
    <td align="center">SSH keys</td>
    <td align="center">SSH hosts</td>
  </tr>
</table>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/ssh-hosts-write-dark.png">
  <img src="docs/screenshots/ssh-hosts-write-light.png" alt="The write-config dialog: a line diff of ~/.ssh/config where only the lines between the wardlight markers change">
</picture>
<p align="center"><sub>Writing hosts to <code>~/.ssh/config</code>: only the lines between Wardlight's markers change, and you see the diff first.</sub></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/backup-import-dark.png">
  <img src="docs/screenshots/backup-import-light.png" alt="Importing a Bitwarden export: 1 new, 1 changed, 0 identical, with the one login changed in both places and which version wins">
</picture>
<p align="center"><sub>Importing: you see what's new, what changed and which version wins before anything is written.</sub></p>

## Install

Download the file for your system from the
[latest release](https://github.com/amiralibg/wardlight/releases/latest).

**macOS** (Apple silicon and Intel): open `Wardlight-<version>-macos.dmg` and
drag Wardlight to Applications. The app isn't notarized by Apple yet, so the
first time, run this in Terminal before opening it:

```sh
xattr -dr com.apple.quarantine /Applications/Wardlight.app
```

**Windows** (x64): unzip `Wardlight-<version>-windows-x64.zip` and run
`Wardlight.exe`.

**Linux** (x86_64): unpack the tarball and run its installer, which copies
the app, its icon and a desktop entry into `~/.local`:

```sh
tar xzf wardlight-<version>-linux-x86_64.tar.gz
./wardlight-<version>/install.sh
```

### Updates

Wardlight checks GitHub for a new release shortly after it starts and every
six hours after that. When one is out, the status bar says so. On macOS,
**Install and restart** downloads the new `.dmg`, checks it against the
release's `SHA256SUMS.txt`, verifies the app's signature and version, swaps
it in place and reopens Wardlight. On Windows and Linux it opens the release
page. You can also check from **Wardlight → Check for Updates…** or `⌘K`.
The check only asks `api.github.com` for the latest release; to turn it off,
set `"check_updates": false` in Wardlight's `settings.json` (next to the
vault on macOS, in `~/.config/wardlight` on Linux, `%APPDATA%\wardlight\Wardlight\config` on Windows).

Try it without your own data first: `wardlight --demo` opens a throwaway
vault full of made-up logins, keys and hosts (the password is
`wardlight-demo`).

## Import your passwords

Export from your browser or password manager, then drop the file on
Wardlight's window (or **Backups → import**). You pick which CSV column is
which, see what will change, and confirm.

The same works from a terminal (quit Wardlight first):

```sh
wardlight import ~/Downloads/passwords.csv --delete-source
```

It reads CSV exports from Firefox, Zen, LibreWolf, Chrome, Edge, Brave,
Safari, 1Password, KeePass and LastPass (columns are recognized from the
header row) and Bitwarden's unencrypted JSON export. It shows how many logins
are new, updated or identical and asks before writing. Running it again with
the same file changes nothing. `--delete-source` removes the plain-text export
afterwards.

On macOS, `wardlight` lives at
`/Applications/Wardlight.app/Contents/MacOS/wardlight`. For Zen, Firefox and
LibreWolf, [`scripts/import-zen.sh`](scripts/import-zen.sh) walks you through
the export (`about:logins` → ⋯ → Export passwords…) and runs the import.

### SSH hosts from your shell history

`wardlight import` also reads SSH config files: each `Host` becomes an SSH
host, matched by alias like **Servers → import**. To bring in the servers
you've been typing `ssh user@host` for:

```sh
python3 scripts/ssh-history-hosts.py > history-hosts.conf   # review it
wardlight import history-hosts.conf
```

[`scripts/ssh-history-hosts.py`](scripts/ssh-history-hosts.py) reads zsh, bash
and fish history (terminals like Ghostty keep none of their own) and keeps the
users you connect as at least twice per host (`--min-uses`).

## How the SSH agent works

Wardlight listens on `~/.ssh/wardlight.sock`. **Servers → Set up** adds a
block to `~/.ssh/config` with an entry per server:

```text
Host prod-db
    HostName 10.20.0.31
    User postgres
    IdentityAgent ~/.ssh/wardlight.sock
    IdentityFile ~/.ssh/wardlight/deploy-2026.pub
    IdentitiesOnly yes
    ProxyJump bastion
```

The `.pub` file is the public half, which tells `ssh` which key to ask for. To
use the agent for something that isn't in the vault, such as GitHub, add the
same three lines to your own entry.

The request names the app behind `ssh` from its parent processes, and the
server from the host key that OpenSSH 8.9 and newer pass to agents. A request
that arrives over a forwarded connection says so and always asks. If the vault
is locked, `ssh` waits up to 90 seconds while you unlock it.

Keep Wardlight running for this: closing the window on a Mac leaves it in the
menu bar, and Settings can open it when you log in. The agent isn't available
on Windows yet.

Servers are checked for an answer when you look at them, at most every five
minutes each. A check is one connection that reads the SSH greeting, which
some servers log.

## Keyboard

| Key | Action |
| --- | --- |
| `⇧⌘ Space` | Quick access, from any app (macOS) |
| `⌘K` | Go to anything, run any action |
| `⌘1` `⌘2` `⌘3` `⌘4` `⌘,` | Logins, Servers, SSH keys, Backups, Settings |
| `⌘N` | New login, server or key (depends on the screen) |
| `⌘F` | Search the list |
| `⌘L` | Lock |
| `↑` `↓` | Move through the list |
| `↵` | Open the site with the password copied; connect to the server |
| `C` `U` `T` | Copy password (or the ssh command), username, one-time code |
| `R` `E` `F` `H` | Show, edit, favorite, history |
| `M` `W` | Map or list, SSH config (Servers) |
| `P` `F` `X` | Copy public key, copy fingerprint, export (SSH keys) |

On Windows and Linux, `⌘` is `Ctrl`.

## The vault file

The vault is one file:

| OS | Location |
| --- | --- |
| macOS | `~/Library/Application Support/dev.wardlight.Wardlight/vault.ward` |
| Windows | `%APPDATA%\wardlight\Wardlight\data\vault.ward` |
| Linux | `~/.local/share/wardlight/vault.ward` |

It's a JSON document encrypted with **XChaCha20-Poly1305**, using a key
derived from your master password with **Argon2id** (64 MiB, 3 passes). The
92-byte header is authenticated along with the ciphertext, so tampering with
any header field, including the KDF settings, makes the file fail to open:

```text
offset size  field
     0    4  magic "WARD"
     4    2  format version (u16 LE), currently 1
     6    1  kind: 1 = vault, 2 = backup
     7    1  reserved, 0
     8    4  Argon2id memory, KiB (u32 LE)
    12    4  Argon2id iterations (u32 LE)
    16    4  Argon2id lanes (u32 LE)
    20   16  salt
    36   24  XChaCha20-Poly1305 nonce (fresh for every write)
    60   32  password check: SHA-256("wardlight/check/v1" || verifier)
    92    …  ciphertext of the JSON payload + 16-byte Poly1305 tag
```

Every save writes a new file and renames it into place, keeping the last
three versions as `vault.ward.bak1` to `.bak3`. Encrypted backups
(`.wardlight`) use the same container with `kind = 2`. Secrets are zeroed in
memory when the vault locks.

Wardlight hasn't had an independent security review. The cryptography comes
from the RustCrypto crates (`argon2`, `chacha20poly1305`); the file handling
is in [`crates/vault`](crates/vault).

## Status

0.0.1 is a preview. What works and what's next:

- [x] Vault: create, unlock, auto-lock, lock on sleep, keychain "remember this device"
- [x] Passwords and one-time codes
- [x] SSH keys and SSH hosts, `~/.ssh/config` import and write
- [x] `wardlight import` for browser and password-manager exports, and SSH hosts from an SSH config or your shell history
- [x] Updates from GitHub releases (in place on macOS)
- [x] Backups: scheduled backups, encrypted and plain exports, import with review (merge or replace)
- [x] Settings: theme, look, accent, auto-lock, clipboard time, remember this device, change the master password, backup schedule
- [x] Password generator (⌘G) and the `⌘K` palette across passwords, hosts, keys and actions
- [x] An SSH agent for the vault's keys, with an approval per app (macOS and Linux)
- [x] Server map, tunnels and saved commands; quick access from any app (macOS)
- [ ] File transfer, and the agent on Windows
- [x] Touch ID, Windows Hello and fingerprint unlock; translucent window
- [ ] Browser autofill, sync through a folder you choose

## Build from source

Wardlight uses [lumen](https://github.com/amiralibg/lumen) for its UI, checked
out next to this repository:

```sh
git clone https://github.com/amiralibg/lumen
git clone https://github.com/amiralibg/wardlight
cd wardlight
cargo run --release -- --demo
```

Requirements:

- **Rust** 1.85 or newer.
- **macOS**: Xcode (GPUI compiles its Metal shaders with it). If you only
  have the Command Line Tools, run
  `xcodebuild -downloadComponent MetalToolchain`, or add
  `--features gpui/runtime_shaders` to compile the shaders at launch instead.
- **Linux**: Vulkan, Wayland and X11 development packages. On Debian or Ubuntu:

  ```sh
  sudo apt install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libasound2-dev \
    libssl-dev libzstd-dev libvulkan-dev libgtk-3-dev libdbus-1-dev
  ```

- **Windows**: the MSVC toolchain.

Useful commands:

```sh
cargo test --workspace --exclude wardlight   # the vault and SSH crates
scripts/bundle-macos.sh                      # dist/Wardlight.app and a .dmg
cargo run -p wardlight-brand                 # re-render icons and wordmarks
```

The workspace:

| Path | What's in it |
| --- | --- |
| `app/` | The desktop app: GPUI shell, title bar, lumen screens |
| `crates/vault` | The vault format, crypto, merge, import and export, TOTP, generator |
| `crates/ssh` | Key generation and import/export, `~/.ssh/config` parsing and the managed block |
| `crates/brand` | Renders the icons and wordmarks in `assets/` |

Releases are built by [`.github/workflows/release.yml`](.github/workflows/release.yml)
when a `v*` tag is pushed.

## License

MIT or Apache-2.0, at your option. Site marks are from
[Simple Icons](https://simpleicons.org) (CC0); the brands belong to their owners.
