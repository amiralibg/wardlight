//! `ssh` commands and opening them in a terminal.

use std::process::Command;

use wardlight_vault::SshHost;

use crate::config::Identity;

/// The `ssh` invocation for a host as an argv (no shell involved).
/// With `via_config`, the alias is enough because `~/.ssh/config` has it.
pub fn ssh_args(h: &SshHost, identity: Option<&Identity>, via_config: bool) -> Vec<String> {
    if via_config {
        return vec!["ssh".into(), h.alias.clone()];
    }
    let mut a = vec!["ssh".to_owned()];
    if h.port != 22 && h.port != 0 {
        a.push("-p".into());
        a.push(h.port.to_string());
    }
    match identity.cloned().or_else(|| h.identity_file.clone().map(Identity::File)) {
        Some(Identity::File(f)) => a.extend(["-i".into(), f]),
        Some(Identity::Agent { socket, public }) => {
            a.extend(["-o".into(), format!("IdentityAgent={socket}"), "-o".into(), "IdentitiesOnly=yes".into(), "-i".into(), public]);
        }
        None => {}
    }
    if !h.jump_host.is_empty() {
        a.push("-J".into());
        a.push(h.jump_host.clone());
    }
    for (k, v) in &h.options {
        a.push("-o".into());
        a.push(format!("{k}={v}"));
    }
    let host = if h.hostname.is_empty() { &h.alias } else { &h.hostname };
    a.push(if h.user.is_empty() { host.clone() } else { format!("{}@{host}", h.user) });
    a
}

/// POSIX shell quoting for display and for terminals that take one string.
pub fn shell_quote(arg: &str) -> String {
    if !arg.is_empty() && arg.chars().all(|c| c.is_ascii_alphanumeric() || "-_./@:=,+%~".contains(c)) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// The command as one copyable line.
pub fn command_line(args: &[String]) -> String {
    args.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" ")
}

/// A terminal app Wardlight can open `ssh` in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Terminal {
    /// macOS: Ghostty, iTerm, then Terminal, whichever is installed first.
    /// Windows: Windows Terminal, else cmd. Linux: `$TERMINAL`, then the
    /// usual ones.
    #[default]
    Auto,
    Ghostty,
    ITerm,
    /// Apple's Terminal.
    Apple,
}

impl Terminal {
    pub fn name(self) -> &'static str {
        match self {
            Terminal::Auto => "your terminal",
            Terminal::Ghostty => "Ghostty",
            Terminal::ITerm => "iTerm",
            Terminal::Apple => "Terminal",
        }
    }

    /// The macOS terminals installed here, in the order `Auto` prefers them.
    pub fn installed() -> Vec<Terminal> {
        if !cfg!(target_os = "macos") {
            return Vec::new();
        }
        let has = |app: &str| {
            std::path::Path::new("/Applications").join(app).exists()
                || crate::config::home().is_some_and(|h| h.join("Applications").join(app).exists())
        };
        let mut v = Vec::new();
        if has("Ghostty.app") {
            v.push(Terminal::Ghostty);
        }
        if has("iTerm.app") {
            v.push(Terminal::ITerm);
        }
        v.push(Terminal::Apple);
        v
    }

    /// The terminal that will open: a chosen one that was uninstalled falls
    /// back to the first installed.
    pub fn resolve(self) -> Terminal {
        let all = Self::installed();
        if all.contains(&self) { self } else { all.first().copied().unwrap_or(Terminal::Auto) }
    }
}

/// The AppleScript that runs `line` in a new tab (or window) of `terminal`.
/// Ghostty gets the line typed into a normal shell, so the tab stays when
/// the session ends and the command is in its history.
pub fn applescript(terminal: Terminal, line: &str) -> String {
    let esc = line.replace('\\', "\\\\").replace('"', "\\\"");
    match terminal {
        Terminal::Ghostty => format!(
            r#"set wasRunning to application "Ghostty" is running
tell application "Ghostty"
    activate
    if not wasRunning then
        repeat 50 times
            if (count of windows) > 0 then exit repeat
            delay 0.1
        end repeat
    end if
    set cfg to new surface configuration
    set initial input of cfg to "{esc}" & linefeed
    if (count of windows) > 0 then
        set spare to selected tab of front window
        new tab in front window with configuration cfg
        if not wasRunning then close tab spare
    else
        new window with configuration cfg
    end if
end tell"#
        ),
        Terminal::ITerm => format!("tell application \"iTerm\"\nactivate\ncreate window with default profile command \"{esc}\"\nend tell"),
        Terminal::Auto | Terminal::Apple => format!("tell application \"Terminal\"\nactivate\ndo script \"{esc}\"\nend tell"),
    }
}

/// Opens `args` in `terminal`. On macOS this waits for the terminal to
/// answer (the first time, macOS asks whether Wardlight may control it), so
/// call it off the UI thread.
#[allow(clippy::needless_return)] // one cfg branch per OS
pub fn open_in_terminal(args: &[String], terminal: Terminal) -> Result<(), String> {
    let line = command_line(args);
    #[cfg(target_os = "macos")]
    {
        let terminal = terminal.resolve();
        let out = Command::new("osascript").arg("-e").arg(applescript(terminal, &line)).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(());
        }
        let e = String::from_utf8_lossy(&out.stderr);
        return Err(if e.contains("-1743") {
            format!("macOS is blocking it. Allow Wardlight to control {} in System Settings → Privacy & Security → Automation.", terminal.name())
        } else {
            e.trim().to_owned()
        });
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (&line, terminal);
        if Command::new("wt.exe").arg("new-tab").args(args).spawn().is_ok() {
            return Ok(());
        }
        return Command::new("cmd").args(["/c", "start", "cmd", "/k"]).args(args).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = (&line, terminal);
        let mut candidates: Vec<(String, Vec<&str>)> = Vec::new();
        if let Ok(t) = std::env::var("TERMINAL") {
            candidates.push((t, vec!["-e"]));
        }
        candidates.push(("ghostty".into(), vec!["-e"]));
        candidates.push(("gnome-terminal".into(), vec!["--"]));
        candidates.push(("konsole".into(), vec!["-e"]));
        candidates.push(("x-terminal-emulator".into(), vec!["-e"]));
        candidates.push(("xterm".into(), vec!["-e"]));
        for (term, pre) in candidates {
            if Command::new(&term).args(&pre).args(args).spawn().is_ok() {
                return Ok(());
            }
        }
        Err("no terminal found; set $TERMINAL".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_args() {
        let h = SshHost {
            alias: "prod".into(),
            hostname: "10.0.0.1".into(),
            user: "deploy".into(),
            port: 2222,
            jump_host: "bastion".into(),
            options: vec![("ServerAliveInterval".into(), "30".into())],
            ..SshHost::default()
        };
        let a = ssh_args(&h, Some(&Identity::File("/home/me/.ssh/wardlight/deploy".into())), false);
        assert_eq!(command_line(&a), "ssh -p 2222 -i /home/me/.ssh/wardlight/deploy -J bastion -o ServerAliveInterval=30 deploy@10.0.0.1");
        assert_eq!(ssh_args(&h, None, true), ["ssh", "prod"]);
        let agent = Identity::Agent { socket: "/s".into(), public: "/k.pub".into() };
        let h = SshHost { alias: "a".into(), ..SshHost::default() };
        assert_eq!(command_line(&ssh_args(&h, Some(&agent), false)), "ssh -o IdentityAgent=/s -o IdentitiesOnly=yes -i /k.pub a");
    }

    /// Compiles (never runs) each script, against the installed app's own
    /// scripting terms.
    #[cfg(target_os = "macos")]
    #[test]
    fn scripts_compile() {
        let dir = tempfile::tempdir().unwrap();
        for t in Terminal::installed() {
            let src = applescript(t, r#"ssh -o "ProxyCommand=a\\b" 'prod'"#);
            let out = Command::new("osacompile").arg("-o").arg(dir.path().join("t.scpt")).arg("-e").arg(&src).output().unwrap();
            assert!(out.status.success(), "{t:?}: {}\n{src}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("plain-arg"), "plain-arg");
        assert_eq!(shell_quote("has space"), "'has space'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
    }
}
