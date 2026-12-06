//! The shared name map of a data pack: the file named "nm" inside a `.vromfs.bin`.
//!
//! BLK documents with format labels 3, 4 and 5 refer to these names instead of carrying
//! their own. Layout, checked against the stock 2.61.0.37 `char.vromfs.bin`:
//!   8 bytes    hash of the names
//!   32 bytes   identifier of the pack's zstd dictionary; all zero when the pack has none
//!   rest       zstd frame holding a name table (name_table.rs)

use crate::byte_io::ByteReader;
use crate::error::{BlkError, Result};
use crate::format::decompress;
use crate::name_table::read_name_table;
use crate::text::BlkText;

const HASH_SIZE: usize = 8;
const DICTIONARY_ID_SIZE: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedNameMap {
    pub names: Vec<BlkText>,
    /// Hex identifier of the pack's zstd dictionary, or `None` when the pack has none.
    pub dictionary_id: Option<String>,
}

pub fn parse_shared_name_map(file: &[u8], dictionary: Option<&[u8]>) -> Result<SharedNameMap> {
    if file.len() <= HASH_SIZE + DICTIONARY_ID_SIZE {
        return Err(BlkError::new("shared name map is too short"));
    }
    let id_bytes = &file[HASH_SIZE..HASH_SIZE + DICTIONARY_ID_SIZE];
    let dictionary_id = if id_bytes.iter().any(|&byte| byte != 0) {
        Some(hex(id_bytes))
    } else {
        None
    };
    let body = decompress(&file[HASH_SIZE + DICTIONARY_ID_SIZE..], dictionary)?;
    let mut reader = ByteReader::new(&body);
    let names = read_name_table(&mut reader)?;
    Ok(SharedNameMap {
        names,
        dictionary_id,
    })
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}
