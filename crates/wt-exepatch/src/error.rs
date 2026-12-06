//! One error type for reading PE files and applying patch definitions.
//!
//! The kind matters to the planner: a `Definition` error is a bug in the definition set and
//! stops the whole build, while `Locate` and `Verify` errors only make one patch unavailable
//! (the game build may simply differ from the one the variant was written for).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file is not a PE32+ executable this code understands.
    Format,
    /// A patch definition is malformed or contradicts itself.
    Definition,
    /// A site could not be found, or was found more than once.
    Locate,
    /// The bytes at the site differ from what the definition expects.
    Verify,
}

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn format(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Format, message)
    }

    pub fn definition(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Definition, message)
    }

    pub fn locate(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Locate, message)
    }

    pub fn verify(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Verify, message)
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::definition(format!("cannot read the patch set: {error}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::definition(format!("invalid JSON: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
