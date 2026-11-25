use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

/// A secret string: zeroized when dropped, redacted in `Debug`.
///
/// It serializes as a plain string because it only ever goes into the
/// encrypted vault payload (or an export the user explicitly confirmed).
#[derive(Clone, Default)]
pub struct Hidden(Zeroizing<String>);

impl Hidden {
    pub fn new(s: impl Into<String>) -> Self {
        Self(Zeroizing::new(s.into()))
    }

    /// The secret's text. Keep the borrow short; don't copy it into logs.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl PartialEq for Hidden {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl Eq for Hidden {}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() { f.write_str("Hidden(empty)") } else { f.write_str("Hidden(<redacted>)") }
    }
}

impl From<&str> for Hidden {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for Hidden {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl Serialize for Hidden {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for Hidden {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Hidden::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_is_redacted() {
        let h = Hidden::new("hunter2");
        assert_eq!(format!("{h:?}"), "Hidden(<redacted>)");
        assert!(!format!("{:?}", vec![h]).contains("hunter2"));
        assert_eq!(format!("{:?}", Hidden::default()), "Hidden(empty)");
    }

    #[test]
    fn serde_round_trip() {
        let h = Hidden::new("s3cret");
        let json = serde_json::to_string(&h).unwrap();
        assert_eq!(json, "\"s3cret\"");
        let back: Hidden = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
    }
}
