//! `wardlight import <file>`: merges a browser or password-manager export
//! into the vault from the terminal.
//!
//! Formats: CSV (Firefox, Zen, LibreWolf, Chrome, Edge, Brave, Safari,
//! 1Password, KeePass, LastPass; columns are guessed from the header) and
//! Bitwarden's unencrypted JSON export.
//!
//! It previews the merge, asks before writing, and refuses to run while the
//! Wardlight app is open (the app keeps the vault in memory and would write
//! over the import on its next save).

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use wardlight_vault::merge::{align_by_identity, merge, preview};
use wardlight_vault::{VaultFile, import};

use crate::config::Paths;

const USAGE: &str = "\
usage: wardlight import <export.csv | bitwarden.json> [--vault <vault.ward>] [--yes] [--delete-source] [--password-stdin]

  --vault <path>     the vault to import into (default: your Wardlight vault)
  --yes              don't ask before writing
  --delete-source    delete the export file after a successful import
  --password-stdin   read the master password from the first line of stdin
";

pub fn run(args: &[String]) -> i32 {
    match import_cmd(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("wardlight: {e}");
            1
        }
    }
}

fn import_cmd(args: &[String]) -> Result<(), String> {
    let mut file: Option<PathBuf> = None;
    let mut vault: Option<PathBuf> = None;
    let (mut yes, mut delete, mut pw_stdin) = (false, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--vault" => vault = Some(it.next().ok_or("--vault needs a path")?.into()),
            "--yes" | "-y" => yes = true,
            "--delete-source" => delete = true,
            "--password-stdin" => pw_stdin = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}\n{USAGE}")),
            other => file = Some(other.into()),
        }
    }
    let file = file.ok_or(USAGE)?;
    let vault_path = vault.unwrap_or_else(|| Paths::platform().vault);
    let vf = VaultFile::new(&vault_path);
    if !vf.exists() {
        return Err(format!("there's no vault at {}. Open Wardlight once to create it, then import.", vault_path.display()));
    }
    if app_running() {
        return Err("Wardlight is open. Quit it first (⌘Q): the app would overwrite the import when it next saves.".into());
    }

    let bytes = std::fs::read(&file).map_err(|e| format!("couldn't read {}: {e}", file.display()))?;
    let imported = parse(&file, &bytes)?;
    if imported.entries.is_empty() {
        return Err(format!("no logins found in {}", file.display()));
    }
    println!("{}: {} logins", file.display(), imported.entries.len());
    for s in imported.skipped.iter().take(10) {
        println!("  skipped {s}");
    }

    let password = zeroize::Zeroizing::new(if pw_stdin {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
        line.trim_end_matches(['\r', '\n']).to_owned()
    } else {
        rpassword::prompt_password(format!("Master password for {}: ", vault_path.display())).map_err(|e| e.to_string())?
    });
    eprint!("Unlocking… ");
    let (mut local, session) = vf.unlock(&password).map_err(|e| match e {
        wardlight_vault::Error::WrongPassword => "that's not the master password".to_owned(),
        other => other.to_string(),
    })?;
    eprintln!("done");

    let mut incoming = wardlight_vault::Vault { entries: imported.entries, folders: imported.folders, ..Default::default() };
    align_by_identity(&local, &mut incoming.entries);
    let plan = preview(&local, &incoming);
    let t = plan.entries;
    println!("Will add {} new, update {} (newer in the export), leave {} identical.", t.new, t.changed, t.identical);
    for c in plan.conflicts.iter().take(10) {
        let side = if c.winner == wardlight_vault::merge::Side::Incoming { "export wins" } else { "vault wins" };
        println!("  both changed: {} ({side}; the losing password goes to its history)", c.title);
    }
    if t.new + t.changed == 0 {
        println!("Nothing to do.");
        return finish(&file, delete);
    }
    if !yes && !confirm("Write these changes to the vault? [y/N] ")? {
        println!("Nothing written.");
        return Ok(());
    }
    merge(&mut local, &incoming);
    for f in incoming.folders {
        if !local.folders.contains(&f) {
            local.folders.push(f);
        }
    }
    vf.save(&session, &local).map_err(|e| format!("couldn't save the vault: {e}"))?;
    println!("Saved. The previous vault file is kept as {}.", vf.backup_path(1).display());
    finish(&file, delete)
}

fn parse(file: &Path, bytes: &[u8]) -> Result<import::Imported, String> {
    let is_json = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) || bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    if is_json {
        return import::bitwarden_json(bytes).map_err(|e| e.to_string());
    }
    let table = import::parse_csv(bytes).map_err(|e| e.to_string())?;
    let map = import::ColumnMap::guess(&table.headers);
    if map.password.is_none() {
        return Err(format!("couldn't find a password column in the header ({})", table.headers.join(", ")));
    }
    Ok(import::csv_entries(&table, &map))
}

fn finish(file: &Path, delete: bool) -> Result<(), String> {
    if delete {
        std::fs::remove_file(file).map_err(|e| format!("imported, but couldn't delete {}: {e}", file.display()))?;
        println!("Deleted {}. Empty the Trash too if you moved a copy there.", file.display());
    } else {
        println!("The export at {} holds your passwords in plain text. Delete it when you're done.", file.display());
    }
    Ok(())
}

fn confirm(prompt: &str) -> Result<bool, String> {
    print!("{prompt}");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Is another Wardlight process running? (Best effort: pgrep on macOS and
/// Linux, tasklist on Windows.)
fn app_running() -> bool {
    let me = std::process::id();
    #[cfg(unix)]
    let out = std::process::Command::new("pgrep").args(["-x", "wardlight"]).output();
    #[cfg(windows)]
    let out = std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq wardlight.exe", "/FO", "CSV", "/NH"]).output();
    let Ok(out) = out else { return false };
    let text = String::from_utf8_lossy(&out.stdout);
    #[cfg(unix)]
    return text.lines().filter_map(|l| l.trim().parse::<u32>().ok()).any(|pid| pid != me);
    #[cfg(windows)]
    return text.lines().filter_map(|l| l.split(',').nth(1)).filter_map(|p| p.trim_matches('"').parse::<u32>().ok()).any(|pid| pid != me);
}
