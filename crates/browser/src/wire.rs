//! Messages between the extension and the app: JSON, each with its length in
//! front (a native-endian `u32`), which is what browsers speak to native
//! messaging hosts. The socket carries the same frames, so the helper in
//! between never has to read them.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use wardlight_vault::Hidden;
use zeroize::Zeroizing;

/// Chrome's own limit for what a host may send.
pub const MAX: usize = 1024 * 1024;

/// Which sign-in fields a page has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Fields {
    pub user: bool,
    pub pass: bool,
    pub code: bool,
}

impl Fields {
    pub fn any(self) -> bool {
        self.user || self.pass || self.code
    }

    /// Only the one-time code is left to type.
    pub fn only_code(self) -> bool {
        self.code && !self.pass
    }
}

/// A frame with sign-in fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Form {
    /// The frame's address and the address bar's, from the browser and not
    /// from the page.
    pub url: String,
    pub top: String,
    pub fields: Fields,
    /// Where the extension will find it again. The app only hands it back.
    pub at: serde_json::Value,
}

/// From the extension.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Said {
    Hello {
        /// From the day the person allowed this browser.
        #[serde(default)]
        token: Hidden,
        #[serde(default)]
        version: String,
    },
    /// Is there a login for this page? Answered with yes or no.
    Look {
        id: u64,
        form: Form,
        /// It's the tab its window shows.
        #[serde(default)]
        active: bool,
    },
    /// The person clicked the lantern in a field. `sure` says the extension
    /// could tell that it was in plain sight.
    Want {
        form: Form,
        #[serde(default)]
        sure: bool,
    },
    /// The answer to [`Tell::Front`]: the tab in front, and its sign-in
    /// fields if it has any.
    Front {
        id: u64,
        #[serde(default)]
        focused: bool,
        #[serde(default)]
        url: String,
        #[serde(default)]
        form: Option<Form>,
    },
    /// How a fill went.
    Filled {
        id: u64,
        #[serde(default)]
        ok: bool,
    },
}

/// What the extension may know about the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Not running (the helper says this one).
    Closed,
    Locked,
    /// The person hasn't allowed this browser.
    Stranger,
    Open,
}

/// To the extension.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    /// Who are you?
    Hello,
    Status { status: Status },
    /// The person allowed this browser; show this next time.
    Welcome { token: Hidden },
    Lit { id: u64, lit: bool },
    /// Start again from the folder, where there's a newer extension now.
    Reload,
    /// What's in front?
    Front { id: u64 },
    /// The one message with a secret in it. Only what the form has room for
    /// is set, and only if the page is still at `origin`.
    Fill {
        id: u64,
        at: serde_json::Value,
        origin: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pass: Option<Hidden>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<Hidden>,
    },
}

/// Reads one frame; `None` at the end of the stream.
pub fn read(from: &mut impl Read) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match from.read(&mut len[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let n = u32::from_ne_bytes(len) as usize;
    if n == 0 || n > MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a message of an impossible size"));
    }
    let mut msg = Zeroizing::new(vec![0u8; n]);
    from.read_exact(&mut msg)?;
    Ok(Some(msg))
}

pub fn write(to: &mut impl Write, msg: &[u8]) -> io::Result<()> {
    // One write, so nothing else lands between the length and the message.
    let mut out = Zeroizing::new(Vec::with_capacity(msg.len() + 4));
    out.extend_from_slice(&(msg.len() as u32).to_ne_bytes());
    out.extend_from_slice(msg);
    to.write_all(&out)?;
    to.flush()
}

impl Tell {
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        // Room enough that growing doesn't leave a copy of a password behind.
        let mut out = Zeroizing::new(Vec::with_capacity(4096));
        // Maps with string keys and no custom serializers: this can't fail.
        let _ = serde_json::to_writer(&mut *out, self);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_go_round() {
        let mut buf = Vec::new();
        write(&mut buf, b"{}").unwrap();
        write(&mut buf, b"[1]").unwrap();
        let mut r = &buf[..];
        assert_eq!(read(&mut r).unwrap().unwrap().as_slice(), b"{}");
        assert_eq!(read(&mut r).unwrap().unwrap().as_slice(), b"[1]");
        assert!(read(&mut r).unwrap().is_none());
    }

    #[test]
    fn broken_frames_are_errors_not_allocations() {
        assert!(read(&mut &[0u8, 0, 0, 0][..]).is_err());
        assert!(read(&mut &[0xff, 0xff, 0xff, 0xff, 1][..]).is_err());
        assert!(read(&mut &[9, 0][..]).is_err());
        assert!(read(&mut &[4, 0, 0, 0, b'{'][..]).is_err());
    }

    #[test]
    fn a_fill_only_names_what_it_carries() {
        let t = Tell::Fill { id: 1, at: serde_json::json!({"tab": 3}), origin: "https://a.example".into(), user: Some("sam".into()), pass: None, code: None };
        assert_eq!(std::str::from_utf8(&t.to_bytes()).unwrap(), r#"{"tell":"fill","id":1,"at":{"tab":3},"origin":"https://a.example","user":"sam"}"#);
    }

    #[test]
    fn hears_the_extension() {
        let s: Said = serde_json::from_str(r#"{"say":"want","form":{"url":"https://a.example/","top":"https://a.example/","fields":{"pass":true},"at":{"tab":1}},"sure":true}"#).unwrap();
        let Said::Want { form, sure: true } = s else { panic!("{s:?}") };
        assert!(form.fields.pass && !form.fields.user);
        // Missing pieces mean no, never yes.
        let s: Said = serde_json::from_str(r#"{"say":"want","form":{}}"#).unwrap();
        assert!(matches!(s, Said::Want { sure: false, form } if !form.fields.any()));
        assert!(serde_json::from_str::<Said>(r#"{"say":"dump"}"#).is_err());
    }
}
