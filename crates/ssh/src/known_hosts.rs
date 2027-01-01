//! Which server a host key belongs to, from `known_hosts`.

use data_encoding::BASE64;
use hmac::{Hmac, Mac};
use sha1::Sha1;

/// How `known_hosts` writes a host: the bare name on port 22, `[name]:port`
/// otherwise.
fn written(host: &str, port: u16) -> String {
    if port == 22 || port == 0 { host.to_ascii_lowercase() } else { format!("[{}]:{port}", host.to_ascii_lowercase()) }
}

fn names(field: &str, want: &str) -> bool {
    // `|1|salt|hash`: HashKnownHosts.
    if let Some(rest) = field.strip_prefix("|1|") {
        let Some((salt, hash)) = rest.split_once('|') else { return false };
        let (Ok(salt), Ok(hash)) = (BASE64.decode(salt.as_bytes()), BASE64.decode(hash.as_bytes())) else { return false };
        let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&salt) else { return false };
        mac.update(want.as_bytes());
        return mac.verify_slice(&hash).is_ok();
    }
    field.split(',').any(|n| n.eq_ignore_ascii_case(want))
}

fn lines<'a>(text: &'a str, key_blob: &'a [u8]) -> impl Iterator<Item = &'a str> {
    text.lines().filter_map(move |l| {
        let l = l.trim();
        // Markers (`@revoked`, `@cert-authority`) don't name one server's key.
        if l.is_empty() || l.starts_with('#') || l.starts_with('@') {
            return None;
        }
        let mut f = l.split_whitespace();
        let (hosts, _kind, key) = (f.next()?, f.next()?, f.next()?);
        (BASE64.decode(key.as_bytes()).ok()? == key_blob).then_some(hosts)
    })
}

/// Is `host:port` recorded with this key?
pub fn has(text: &str, key_blob: &[u8], host: &str, port: u16) -> bool {
    let want = written(host, port);
    lines(text, key_blob).any(|f| names(f, &want))
}

/// A readable name for the key's server, if `known_hosts` isn't hashed.
pub fn any_name(text: &str, key_blob: &[u8]) -> Option<String> {
    lines(text, key_blob).filter(|f| !f.starts_with("|1|")).filter_map(|f| f.split(',').next()).next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_ported_and_hashed() {
        let blob = b"host key bytes";
        let key = BASE64.encode(blob);
        let salt = b"0123456789abcdefghij";
        let mut mac = Hmac::<Sha1>::new_from_slice(salt).unwrap();
        mac.update(b"secret.example");
        let hashed = format!("|1|{}|{}", BASE64.encode(salt), BASE64.encode(&mac.finalize().into_bytes()));
        let text = format!(
            "# comment\n@revoked old.example ssh-ed25519 {key}\n{hashed} ssh-ed25519 {key}\n[bastion.example]:2222,[10.0.0.1]:2222 ssh-ed25519 {key}\nother.example ssh-ed25519 {}\n",
            BASE64.encode(b"different")
        );
        assert!(has(&text, blob, "bastion.example", 2222));
        assert!(has(&text, blob, "10.0.0.1", 2222));
        assert!(!has(&text, blob, "bastion.example", 22));
        assert!(has(&text, blob, "Secret.Example", 22));
        assert!(!has(&text, blob, "other.example", 22));
        assert!(!has(&text, blob, "old.example", 22));
        assert_eq!(any_name(&text, blob).as_deref(), Some("[bastion.example]:2222"));
        assert_eq!(any_name(&text, b"nobody"), None);
    }
}
