//! `ssh` commands and opening them in a terminal.

use std::process::Command;

use wardlight_vault::SshHost;

/// The `ssh` invocation for a host as an argv (no shell involved).
/// With `via_config`, the alias is enough because `~/.ssh/config` has it.
pub fn ssh_args(h: &SshHost, identity: Option<&str>, via_config: bool) -> Vec<String> {
    if via_config {
        return vec!["ssh".into(), h.alias.clone()];
    }
    let mut a = vec!["ssh".to_owned()];
    if h.port != 22 && h.port != 0 {
        a.push("-p".into());
        a.push(h.port.to_string());
    }
    if let Some(id) = identity.map(str::to_owned).or_else(|| h.identity_file.clone()) {
        a.push("-i".into());
        a.push(id);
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

/// Opens `args` in the platform's terminal:
/// macOS: iTerm if installed, else Terminal; Windows: Windows Terminal, else
/// cmd; Linux: `$TERMINAL`, gnome-terminal, konsole, x-terminal-emulator, xterm.
#[allow(clippy::needless_return)] // one cfg branch per OS
pub fn open_in_terminal(args: &[String]) -> Result<(), String> {
    let line = command_line(args);
    #[cfg(target_os = "macos")]
    {
        let esc = line.replace('\\', "\\\\").replace('"', "\\\"");
        let iterm = std::path::Path::new("/Applications/iTerm.app").exists();
        let script = if iterm {
            format!("tell application \"iTerm\"\nactivate\ncreate window with default profile command \"{esc}\"\nend tell")
        } else {
            format!("tell application \"Terminal\"\nactivate\ndo script \"{esc}\"\nend tell")
        };
        return Command::new("osascript").arg("-e").arg(script).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(target_os = "windows")]
    {
        let _ = &line;
        if Command::new("wt.exe").arg("new-tab").args(args).spawn().is_ok() {
            return Ok(());
        }
        return Command::new("cmd").args(["/c", "start", "cmd", "/k"]).args(args).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = &line;
        let mut candidates: Vec<(String, Vec<&str>)> = Vec::new();
        if let Ok(t) = std::env::var("TERMINAL") {
            candidates.push((t, vec!["-e"]));
        }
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
        let a = ssh_args(&h, Some("/home/me/.ssh/wardlight/deploy"), false);
        assert_eq!(command_line(&a), "ssh -p 2222 -i /home/me/.ssh/wardlight/deploy -J bastion -o ServerAliveInterval=30 deploy@10.0.0.1");
        assert_eq!(ssh_args(&h, None, true), ["ssh", "prod"]);
    }

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("plain-arg"), "plain-arg");
        assert_eq!(shell_quote("has space"), "'has space'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
    }
}
