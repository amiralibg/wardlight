//! Importing from other password managers: Bitwarden's unencrypted JSON
//! export and generic CSV with a user-confirmed column mapping.
//!
//! Importers only build [`Entry`] values. The caller aligns them with
//! [`crate::merge::align_by_identity`], previews and merges.

use serde::Deserialize;

use crate::model::Entry;
use crate::time::{now_ms, parse_rfc3339};
use crate::{Error, Hidden, Result};

/// Entries plus a note of what couldn't be imported.
#[derive(Debug, Default)]
pub struct Imported {
    pub entries: Vec<Entry>,
    pub folders: Vec<String>,
    /// Item names skipped, with the reason (e.g. "card: not supported").
    pub skipped: Vec<String>,
}

// ---- Bitwarden ----------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BwExport {
    #[serde(default)]
    encrypted: bool,
    #[serde(default)]
    folders: Vec<BwFolder>,
    #[serde(default)]
    items: Vec<BwItem>,
}

#[derive(Deserialize)]
struct BwFolder {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BwItem {
    #[serde(rename = "type")]
    kind: u8,
    #[serde(default)]
    name: String,
    notes: Option<String>,
    #[serde(default)]
    favorite: bool,
    folder_id: Option<String>,
    login: Option<BwLogin>,
    revision_date: Option<String>,
    creation_date: Option<String>,
    #[serde(default)]
    fields: Vec<BwField>,
    #[serde(default)]
    password_history: Option<Vec<BwHistory>>,
}

#[derive(Deserialize)]
struct BwLogin {
    username: Option<String>,
    password: Option<String>,
    totp: Option<String>,
    #[serde(default)]
    uris: Option<Vec<BwUri>>,
}

#[derive(Deserialize)]
struct BwUri {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct BwField {
    name: Option<String>,
    value: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BwHistory {
    password: Option<String>,
    last_used_date: Option<String>,
}

/// Parses a Bitwarden unencrypted JSON export (logins and secure notes).
pub fn bitwarden_json(bytes: &[u8]) -> Result<Imported> {
    let bw: BwExport = serde_json::from_slice(bytes).map_err(|e| Error::Import(format!("not a Bitwarden JSON export ({e})")))?;
    if bw.encrypted {
        return Err(Error::Import("this is an encrypted Bitwarden export; export again as \"JSON\" (not \"JSON (Encrypted)\")".into()));
    }
    let folder_name = |id: &Option<String>| id.as_ref().and_then(|id| bw.folders.iter().find(|f| &f.id == id)).map(|f| f.name.clone());
    let mut out = Imported { folders: bw.folders.iter().map(|f| f.name.clone()).collect(), ..Imported::default() };
    for item in &bw.items {
        let mut e = Entry::new(item.name.clone());
        e.favorite = item.favorite;
        e.folder = folder_name(&item.folder_id);
        let mut notes = item.notes.clone().unwrap_or_default();
        for f in &item.fields {
            let (n, v) = (f.name.as_deref().unwrap_or(""), f.value.as_deref().unwrap_or(""));
            if !n.is_empty() || !v.is_empty() {
                if !notes.is_empty() {
                    notes.push('\n');
                }
                notes.push_str(&format!("{n}: {v}"));
            }
        }
        e.notes = Hidden::new(notes);
        match item.kind {
            1 => {
                if let Some(login) = &item.login {
                    e.username = login.username.clone().unwrap_or_default();
                    e.password = Hidden::new(login.password.clone().unwrap_or_default());
                    e.totp = Hidden::new(login.totp.clone().unwrap_or_default());
                    e.url = login.uris.as_ref().and_then(|u| u.iter().find_map(|u| u.uri.clone())).unwrap_or_default();
                }
            }
            2 => e.tags.push("note".into()),
            3 => {
                out.skipped.push(format!("{}: payment cards aren't supported", item.name));
                continue;
            }
            4 => {
                out.skipped.push(format!("{}: identities aren't supported", item.name));
                continue;
            }
            k => {
                out.skipped.push(format!("{}: unknown item type {k}", item.name));
                continue;
            }
        }
        let now = now_ms();
        e.created_at = item.creation_date.as_deref().and_then(parse_rfc3339).unwrap_or(now);
        e.updated_at = item.revision_date.as_deref().and_then(parse_rfc3339).unwrap_or(e.created_at);
        for h in item.password_history.iter().flatten() {
            if let Some(p) = &h.password {
                e.remember(Hidden::new(p.clone()), h.last_used_date.as_deref().and_then(parse_rfc3339).unwrap_or(0));
            }
        }
        out.entries.push(e);
    }
    Ok(out)
}

// ---- CSV ----------------------------------------------------------------

/// A parsed CSV file: headers and rows, before mapping.
#[derive(Debug, Clone)]
pub struct CsvTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Which column feeds which field. `None` leaves the field empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnMap {
    pub title: Option<usize>,
    pub username: Option<usize>,
    pub password: Option<usize>,
    pub url: Option<usize>,
    pub notes: Option<usize>,
    pub totp: Option<usize>,
    pub folder: Option<usize>,
    pub tags: Option<usize>,
    pub favorite: Option<usize>,
}

/// The fields a column can map to, in display order.
pub const FIELDS: [&str; 9] = ["Title", "Username", "Password", "URL", "Notes", "TOTP", "Folder", "Tags", "Favorite"];

impl ColumnMap {
    pub fn get(&self, field: usize) -> Option<usize> {
        [self.title, self.username, self.password, self.url, self.notes, self.totp, self.folder, self.tags, self.favorite][field]
    }

    pub fn set(&mut self, field: usize, col: Option<usize>) {
        let slot = match field {
            0 => &mut self.title,
            1 => &mut self.username,
            2 => &mut self.password,
            3 => &mut self.url,
            4 => &mut self.notes,
            5 => &mut self.totp,
            6 => &mut self.folder,
            7 => &mut self.tags,
            _ => &mut self.favorite,
        };
        *slot = col;
    }

    /// Guesses from common header names (Bitwarden, 1Password, Chrome, Firefox, KeePass, LastPass).
    pub fn guess(headers: &[String]) -> Self {
        let norm: Vec<String> = headers.iter().map(|h| h.trim().to_lowercase().replace([' ', '-'], "_")).collect();
        let find = |names: &[&str]| names.iter().find_map(|n| norm.iter().position(|h| h == n));
        Self {
            title: find(&["title", "name", "account", "site", "item_name"]),
            username: find(&["login_username", "username", "user", "user_name", "login", "email", "login_name"]),
            password: find(&["login_password", "password", "pass", "pwd"]),
            url: find(&["login_uri", "url", "uri", "website", "web_site", "address", "origin_url"]),
            notes: find(&["notes", "note", "extra", "comments", "comment"]),
            totp: find(&["login_totp", "totp", "otp", "otpauth", "one_time_password", "2fa"]),
            folder: find(&["folder", "group", "grouping", "category", "vault"]),
            tags: find(&["tags", "labels", "label"]),
            favorite: find(&["favorite", "fav", "favourite", "starred"]),
        }
    }
}

/// Reads a CSV file with a header row. Delimiter `,` or `;` (sniffed).
pub fn parse_csv(bytes: &[u8]) -> Result<CsvTable> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let delim = if first.matches(';').count() > first.matches(',').count() { b';' } else { b',' };
    let mut rdr = csv::ReaderBuilder::new().delimiter(delim).flexible(true).from_reader(text.as_bytes());
    let headers = rdr.headers().map_err(|e| Error::Import(e.to_string()))?.iter().map(str::to_owned).collect::<Vec<_>>();
    if headers.is_empty() {
        return Err(Error::Import("the CSV file has no header row".into()));
    }
    let mut rows = Vec::new();
    for r in rdr.records() {
        let r = r.map_err(|e| Error::Import(e.to_string()))?;
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        rows.push(r.iter().map(str::to_owned).collect());
    }
    Ok(CsvTable { headers, rows })
}

/// Builds entries from a table with a mapping. Rows with neither a title nor
/// a URL nor a username are skipped.
pub fn csv_entries(table: &CsvTable, map: &ColumnMap) -> Imported {
    let mut out = Imported::default();
    // Firefox-family exports (Firefox, Zen, LibreWolf) carry Unix-ms
    // timestamps; using them keeps "newest wins" honest on re-import.
    let col = |name: &str| table.headers.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let (created_col, changed_col) = (col("timeCreated"), col("timePasswordChanged"));
    for (i, row) in table.rows.iter().enumerate() {
        let cell = |c: Option<usize>| c.and_then(|c| row.get(c)).map(|s| s.trim().to_owned()).unwrap_or_default();
        let url = cell(map.url);
        let username = cell(map.username);
        let mut title = cell(map.title);
        if title.is_empty() {
            let mut probe = Entry::new("");
            probe.url = url.clone();
            title = if !probe.domain().is_empty() { probe.domain().to_owned() } else { username.clone() };
        }
        if title.is_empty() {
            out.skipped.push(format!("row {}: empty", i + 2));
            continue;
        }
        let mut e = Entry::new(title);
        e.username = username;
        e.password = Hidden::new(cell(map.password));
        e.url = url;
        e.notes = Hidden::new(cell(map.notes));
        e.totp = Hidden::new(cell(map.totp));
        let folder = cell(map.folder);
        e.folder = (!folder.is_empty()).then_some(folder);
        e.tags = cell(map.tags).split([',', ';']).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect();
        e.favorite = matches!(cell(map.favorite).to_lowercase().as_str(), "1" | "true" | "yes" | "y" | "x");
        let ms = |c: Option<usize>| cell(c).parse::<i64>().ok().filter(|&t| t > 0 && t <= now_ms());
        if let Some(t) = ms(created_col) {
            e.created_at = t;
            e.updated_at = t;
        }
        if let Some(t) = ms(changed_col) {
            e.updated_at = t.max(e.created_at);
        }
        out.entries.push(e);
    }
    let mut folders: Vec<String> = out.entries.iter().filter_map(|e| e.folder.clone()).collect();
    folders.sort();
    folders.dedup();
    out.folders = folders;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BW: &str = r#"{
      "encrypted": false,
      "folders": [{"id": "f1", "name": "Work"}],
      "items": [
        {"id": "1", "folderId": "f1", "type": 1, "name": "GitHub", "notes": "recovery in safe", "favorite": true,
         "login": {"uris": [{"match": null, "uri": "https://github.com"}], "username": "octo", "password": "pw1", "totp": "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP"},
         "fields": [{"name": "pin", "value": "4321", "type": 1}],
         "passwordHistory": [{"lastUsedDate": "2022-01-01T00:00:00.000Z", "password": "old"}],
         "revisionDate": "2023-05-01T10:00:00.000Z", "creationDate": "2021-01-01T00:00:00.000Z"},
        {"id": "2", "folderId": null, "type": 2, "name": "Wifi", "notes": "guest / tea4two", "secureNote": {"type": 0}},
        {"id": "3", "type": 3, "name": "Visa", "card": {}}
      ]
    }"#;

    #[test]
    fn bitwarden() {
        let imp = bitwarden_json(BW.as_bytes()).unwrap();
        assert_eq!(imp.entries.len(), 2);
        let gh = &imp.entries[0];
        assert_eq!((gh.title.as_str(), gh.username.as_str(), gh.password.expose()), ("GitHub", "octo", "pw1"));
        assert_eq!(gh.folder.as_deref(), Some("Work"));
        assert!(gh.favorite);
        assert!(gh.totp.expose().starts_with("otpauth://"));
        assert_eq!(gh.notes.expose(), "recovery in safe\npin: 4321");
        assert_eq!(gh.history[0].password.expose(), "old");
        assert_eq!(gh.updated_at, parse_rfc3339("2023-05-01T10:00:00Z").unwrap());
        assert_eq!(imp.entries[1].tags, ["note"]);
        assert_eq!(imp.skipped.len(), 1);
    }

    #[test]
    fn bitwarden_encrypted_is_refused() {
        let err = bitwarden_json(br#"{"encrypted": true, "items": []}"#).unwrap_err();
        assert!(err.to_string().contains("encrypted"));
    }

    #[test]
    fn csv_guess_and_map() {
        let csv = "\u{feff}name,url,username,password,note,Grouping\n\
                   Proton,https://proton.me,me@proton.me,\"p,w\",\"multi\nline\",Mail\n\
                   ,https://www.example.org/x,bob,pw2,,\n\
                   ,,,,,\n";
        let t = parse_csv(csv.as_bytes()).unwrap();
        let map = ColumnMap::guess(&t.headers);
        assert_eq!(map.title, Some(0));
        assert_eq!(map.folder, Some(5));
        let imp = csv_entries(&t, &map);
        assert_eq!(imp.entries.len(), 2);
        assert_eq!(imp.entries[0].password.expose(), "p,w");
        assert_eq!(imp.entries[0].notes.expose(), "multi\nline");
        assert_eq!(imp.entries[1].title, "example.org");
        assert_eq!(imp.folders, ["Mail"]);
    }

    #[test]
    fn firefox_family_export() {
        // The header row and quoting Firefox and Zen write from about:logins.
        let csv = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\
                   \"https://github.com\",\"octo\",\"pw1\",,\"https://github.com\",\"{a1}\",\"1600000000000\",\"1700000000000\",\"1650000000000\"\n\
                   \"https://accounts.example.org\",\"\",\"pin\",,\"\",\"{b2}\",\"bogus\",\"\",\"\"\n";
        let t = parse_csv(csv.as_bytes()).unwrap();
        let imp = csv_entries(&t, &ColumnMap::guess(&t.headers));
        assert_eq!(imp.entries.len(), 2);
        let gh = &imp.entries[0];
        assert_eq!((gh.title.as_str(), gh.username.as_str(), gh.password.expose()), ("github.com", "octo", "pw1"));
        assert_eq!((gh.created_at, gh.updated_at), (1_600_000_000_000, 1_650_000_000_000));
        assert_eq!(imp.entries[1].title, "accounts.example.org");
        assert!(imp.entries[1].created_at > 1_700_000_000_000, "unparseable times fall back to now");
    }

    #[test]
    fn csv_semicolons() {
        let t = parse_csv(b"Title;Login;Password\nA;a;1\n").unwrap();
        let map = ColumnMap::guess(&t.headers);
        let imp = csv_entries(&t, &map);
        assert_eq!(imp.entries[0].username, "a");
    }
}
