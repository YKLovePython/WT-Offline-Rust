//! Byte-faithful text for names and string values.
//!
//! The original TypeScript uses JavaScript's "surrogateescape" scheme so that invalid UTF-8
//! in stock game data survives a read/write round trip. Rust `String` cannot hold lone
//! surrogates, so this port stores the raw bytes instead: a `BlkText` is valid UTF-8 when the
//! source was valid UTF-8, and keeps the exact bytes otherwise. Reading and writing is
//! therefore byte-identical without the escape dance.

use std::borrow::Cow;
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlkText(Vec<u8>);

impl BlkText {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `Some` only when the stored bytes are valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl Default for BlkText {
    fn default() -> Self {
        Self::new()
    }
}

impl From<&str> for BlkText {
    fn from(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl From<String> for BlkText {
    fn from(value: String) -> Self {
        Self(value.into_bytes())
    }
}

impl PartialEq<str> for BlkText {
    fn eq(&self, other: &str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl PartialEq<&str> for BlkText {
    fn eq(&self, other: &&str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl PartialEq<String> for BlkText {
    fn eq(&self, other: &String) -> bool {
        self.0 == other.as_bytes()
    }
}

impl fmt::Display for BlkText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

impl fmt::Debug for BlkText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.as_str() {
            Some(text) => f.debug_tuple("BlkText").field(&text).finish(),
            None => f.debug_tuple("BlkText").field(&self.0).finish(),
        }
    }
}
