use std::fmt;

/// The bytes are not a BLK document this code understands, or an edit would make it invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlkError(pub String);

impl BlkError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for BlkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BlkError {}

pub type Result<T> = std::result::Result<T, BlkError>;
