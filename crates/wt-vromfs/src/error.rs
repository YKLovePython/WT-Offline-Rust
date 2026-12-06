use std::fmt;

/// The bytes are not a `.vromfs.bin` data pack this code understands, or an edit would make it invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VromfsError(pub String);

impl VromfsError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for VromfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VromfsError {}

pub type Result<T> = std::result::Result<T, VromfsError>;
