//! Unencrypted exports. The UI only offers these behind a strong confirmation:
//! the output contains every secret in plain text.

use serde::Serialize;

use crate::model::Vault;
use crate::time::to_rfc3339;
use crate::{Error, Result};

#[derive(Serialize)]
struct PlainJson<'a> {
    app: &'static str,
    warning: &'static str,
    exported_at: String,
    #[serde(flatten)]
    vault: &'a Vault,
}

/// The whole vault as pretty JSON (entries, SSH keys including private keys, hosts).
pub fn plain_json(vault: &Vault, now_ms: i64) -> Result<Vec<u8>> {
    let doc = PlainJson {
        app: "Wardlight",
        warning: "UNENCRYPTED: contains every password in plain text",
        exported_at: to_rfc3339(now_ms),
        vault,
    };
    serde_json::to_vec_pretty(&doc).map_err(|e| Error::Format(e.to_string()))
}

/// Password entries as CSV, in a column layout most managers import directly.
pub fn plain_csv(vault: &Vault) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(Vec::new());
    let io = |e: csv::Error| Error::Format(e.to_string());
    w.write_record(["title", "username", "password", "url", "notes", "totp", "folder", "tags", "favorite"]).map_err(io)?;
    for e in &vault.entries {
        w.write_record([
            e.title.as_str(),
            e.username.as_str(),
            e.password.expose(),
            e.url.as_str(),
            e.notes.expose(),
            e.totp.expose(),
            e.folder.as_deref().unwrap_or(""),
            &e.tags.join(","),
            if e.favorite { "1" } else { "" },
        ])
        .map_err(io)?;
    }
    w.into_inner().map_err(|e| Error::Format(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{ColumnMap, csv_entries, parse_csv};
    use crate::model::Entry;

    #[test]
    fn csv_round_trips_through_import() {
        let mut e = Entry::new("Bank, Inc");
        e.username = "me".into();
        e.password = "a\"b,c".into();
        e.tags = vec!["money".into(), "2fa".into()];
        e.favorite = true;
        let v = Vault { entries: vec![e], ..Vault::default() };
        let t = parse_csv(&plain_csv(&v).unwrap()).unwrap();
        let imp = csv_entries(&t, &ColumnMap::guess(&t.headers));
        assert!(imp.entries[0].same_content(&v.entries[0]));
        assert!(String::from_utf8(plain_json(&v, 0).unwrap()).unwrap().contains("UNENCRYPTED"));
    }
}
