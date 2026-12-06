//! One error type for reading a game folder, editing packs and writing a patched copy.

use std::fmt;

use wt_exepatch::ErrorKind;

#[derive(Debug)]
pub enum PatcherError {
    /// The game folder is missing something the patch set needs.
    Layout(String),
    /// A patch definition or its data is malformed.
    Definition(String),
    /// An edit could not be made (a path or value the stock data does not have).
    Edit(String),
    /// Reading or writing a file failed.
    Io(std::io::Error),
    /// A BLK or vromfs layer failed.
    Format(String),
    /// The executable patch engine refused a patch.
    Patch(wt_exepatch::Error),
}

impl PatcherError {
    pub fn layout(message: impl Into<String>) -> Self {
        Self::Layout(message.into())
    }

    pub fn definition(message: impl Into<String>) -> Self {
        Self::Definition(message.into())
    }

    pub fn edit(message: impl Into<String>) -> Self {
        Self::Edit(message.into())
    }

    pub fn format(message: impl Into<String>) -> Self {
        Self::Format(message.into())
    }
}

impl fmt::Display for PatcherError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Layout(message) => write!(formatter, "{message}"),
            Self::Definition(message) => write!(formatter, "{message}"),
            Self::Edit(message) => write!(formatter, "{message}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Format(message) => write!(formatter, "{message}"),
            Self::Patch(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for PatcherError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Patch(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PatcherError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<wt_exepatch::Error> for PatcherError {
    fn from(error: wt_exepatch::Error) -> Self {
        match error.kind() {
            ErrorKind::Definition => Self::Definition(error.to_string()),
            ErrorKind::Format => Self::Format(error.to_string()),
            ErrorKind::Locate | ErrorKind::Verify => Self::Patch(error),
        }
    }
}

impl From<wt_blk::BlkError> for PatcherError {
    fn from(error: wt_blk::BlkError) -> Self {
        Self::Format(error.to_string())
    }
}

impl From<wt_vromfs::VromfsError> for PatcherError {
    fn from(error: wt_vromfs::VromfsError) -> Self {
        Self::Format(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, PatcherError>;
