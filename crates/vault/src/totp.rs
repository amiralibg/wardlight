//! Time-based one-time passwords (RFC 6238).

use std::fmt;

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use zeroize::Zeroizing;

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone)]
pub struct Totp {
    secret: Zeroizing<Vec<u8>>,
    pub digits: u32,
    pub period: u64,
    pub algorithm: Algorithm,
    pub issuer: Option<String>,
    pub account: Option<String>,
}

impl fmt::Debug for Totp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Totp").field("secret", &"<redacted>").field("digits", &self.digits).field("period", &self.period).finish()
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_base32(s: &str) -> Result<Zeroizing<Vec<u8>>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '=').collect::<String>().to_uppercase();
    if clean.is_empty() {
        return Err(Error::Format("empty TOTP secret".into()));
    }
    BASE32_NOPAD.decode(clean.as_bytes()).map(Zeroizing::new).map_err(|_| Error::Format("the TOTP secret isn't valid base32".into()))
}

impl Totp {
    /// Accepts an `otpauth://totp/...` URI or a bare base32 secret.
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        let mut t =
            Self { secret: Zeroizing::new(Vec::new()), digits: 6, period: 30, algorithm: Algorithm::Sha1, issuer: None, account: None };
        if let Some(rest) = input.strip_prefix("otpauth://") {
            let (kind_label, query) = rest.split_once('?').unwrap_or((rest, ""));
            let (kind, label) = kind_label.split_once('/').unwrap_or((kind_label, ""));
            if !kind.eq_ignore_ascii_case("totp") {
                return Err(Error::Format("only time-based (totp) codes are supported".into()));
            }
            let label = percent_decode(label);
            match label.split_once(':') {
                Some((i, a)) => {
                    t.issuer = Some(i.trim().to_owned());
                    t.account = Some(a.trim().to_owned());
                }
                None if !label.is_empty() => t.account = Some(label),
                None => {}
            }
            let mut secret = None;
            for pair in query.split('&') {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let v = percent_decode(v);
                match k.to_ascii_lowercase().as_str() {
                    "secret" => secret = Some(decode_base32(&v)?),
                    "digits" => {
                        t.digits =
                            v.parse().ok().filter(|d| (6..=8).contains(d)).ok_or_else(|| Error::Format("digits must be 6–8".into()))?
                    }
                    "period" => {
                        t.period = v.parse().ok().filter(|p| (1..=300).contains(p)).ok_or_else(|| Error::Format("bad period".into()))?
                    }
                    "algorithm" => {
                        t.algorithm = match v.to_ascii_uppercase().as_str() {
                            "SHA1" => Algorithm::Sha1,
                            "SHA256" => Algorithm::Sha256,
                            "SHA512" => Algorithm::Sha512,
                            _ => return Err(Error::Format("unknown TOTP algorithm".into())),
                        }
                    }
                    "issuer" => t.issuer = Some(v),
                    _ => {}
                }
            }
            t.secret = secret.ok_or_else(|| Error::Format("the otpauth URI has no secret".into()))?;
        } else {
            t.secret = decode_base32(input)?;
        }
        Ok(t)
    }

    fn hotp(&self, counter: u64) -> u32 {
        let msg = counter.to_be_bytes();
        let hash: Vec<u8> = match self.algorithm {
            Algorithm::Sha1 => {
                let mut m = Hmac::<sha1::Sha1>::new_from_slice(&self.secret).expect("any key length");
                m.update(&msg);
                m.finalize().into_bytes().to_vec()
            }
            Algorithm::Sha256 => {
                let mut m = Hmac::<sha2::Sha256>::new_from_slice(&self.secret).expect("any key length");
                m.update(&msg);
                m.finalize().into_bytes().to_vec()
            }
            Algorithm::Sha512 => {
                let mut m = Hmac::<sha2::Sha512>::new_from_slice(&self.secret).expect("any key length");
                m.update(&msg);
                m.finalize().into_bytes().to_vec()
            }
        };
        let off = (hash[hash.len() - 1] & 0x0f) as usize;
        let bin = u32::from_be_bytes([hash[off] & 0x7f, hash[off + 1], hash[off + 2], hash[off + 3]]);
        bin % 10u32.pow(self.digits)
    }

    /// The code for a Unix time in seconds, zero-padded.
    pub fn code_at(&self, unix_secs: u64) -> String {
        format!("{:0width$}", self.hotp(unix_secs / self.period), width = self.digits as usize)
    }

    /// Seconds until the code changes (1..=period).
    pub fn remaining(&self, unix_secs: u64) -> u64 {
        self.period - unix_secs % self.period
    }

    /// The current code and the seconds it has left.
    pub fn now(&self) -> (String, u64) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        (self.code_at(t), self.remaining(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 appendix B: ASCII seeds "12345678901234567890" (SHA1), 32 bytes (SHA256), 64 bytes (SHA512).
    fn uri(seed: &[u8], algo: &str) -> String {
        format!(
            "otpauth://totp/ACME%20Co:alice@example.com?secret={}&digits=8&algorithm={algo}&issuer=ACME%20Co",
            BASE32_NOPAD.encode(seed)
        )
    }

    #[test]
    fn rfc6238_vectors() {
        let s1 = b"12345678901234567890";
        let s256 = b"12345678901234567890123456789012";
        let s512 = b"1234567890123456789012345678901234567890123456789012345678901234";
        let cases: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        let (a, b, c) = (
            Totp::parse(&uri(s1, "SHA1")).unwrap(),
            Totp::parse(&uri(s256, "SHA256")).unwrap(),
            Totp::parse(&uri(s512, "SHA512")).unwrap(),
        );
        assert_eq!(a.issuer.as_deref(), Some("ACME Co"));
        assert_eq!(a.account.as_deref(), Some("alice@example.com"));
        for (t, e1, e256, e512) in cases {
            assert_eq!(a.code_at(t), e1, "sha1 t={t}");
            assert_eq!(b.code_at(t), e256, "sha256 t={t}");
            assert_eq!(c.code_at(t), e512, "sha512 t={t}");
        }
    }

    #[test]
    fn bare_secret_and_countdown() {
        let t = Totp::parse("jbsw y3dp ehpk 3pxp").unwrap();
        assert_eq!(t.code_at(59).len(), 6);
        assert_eq!(t.remaining(59), 1);
        assert_eq!(t.remaining(60), 30);
        assert!(Totp::parse("not base32!").is_err());
        assert!(Totp::parse("otpauth://hotp/x?secret=JBSWY3DP").is_err());
        assert!(!format!("{t:?}").contains("JBSW"));
    }
}
