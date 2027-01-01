//! Small OS helpers.

use std::process::Command;

/// Opens a URL in the default browser. Only http(s) URLs are opened; a bare
/// host gets https:// prepended.
pub fn open_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    let url = if url.starts_with("http://") || url.starts_with("https://") { url.to_owned() } else { format!("https://{url}") };
    if url.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') {
        return Err("that URL can't be opened".into());
    }
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg(&url).spawn();
    #[cfg(target_os = "windows")]
    let r = Command::new("explorer").arg(&url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = Command::new("xdg-open").arg(&url).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Shows a file or folder in the file manager.
pub fn show_file(path: &std::path::Path) -> Result<(), String> {
    if crate::drive::quiet() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let r = Command::new("explorer").arg("/select,").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}
