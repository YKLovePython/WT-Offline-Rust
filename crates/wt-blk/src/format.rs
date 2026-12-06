//! The one-byte format label at the start of a binary BLK, and what follows it.
//!
//! Source: DagorEngine `prog/engine/ioSys/dataBlock/blk_shared.h` (`dblk::BBF_*`) and
//! `blk_parser.cpp` (`DataBlock::loadFromStream`). Any other first byte means a text BLK,
//! which this module does not read.

use std::io::Read;

use crate::byte_io::{ByteReader, ByteWriter};
use crate::dump::{decode_dump, encode_dump, DumpLayout};
use crate::error::{BlkError, Result};
use crate::model::BlkBlock;
use crate::text::BlkText;

pub const LABEL_SELF_CONTAINED: u8 = 1;
pub const LABEL_SELF_CONTAINED_ZSTD: u8 = 2;
pub const LABEL_SHARED_NAMES: u8 = 3;
pub const LABEL_SHARED_NAMES_ZSTD: u8 = 4;
pub const LABEL_SHARED_NAMES_ZSTD_DICTIONARY: u8 = 5;
pub const LABEL_SELF_CONTAINED_DEDUPLICATED: u8 = 6;

/// What a document stored with a shared name map needs from its data pack.
pub struct SharedNameContext<'a> {
    pub names: &'a [BlkText],
    /// The pack's zstd dictionary, needed only for `LABEL_SHARED_NAMES_ZSTD_DICTIONARY`.
    pub dictionary: Option<&'a [u8]>,
}

pub fn decode_blk(bytes: &[u8], shared: Option<&SharedNameContext<'_>>) -> Result<BlkBlock> {
    let mut reader = ByteReader::new(bytes);
    let label = reader.u8()?;
    match label {
        LABEL_SELF_CONTAINED => decode_dump(
            &mut reader,
            &DumpLayout {
                shared_names: &[],
                deduplicated: false,
            },
        ),
        LABEL_SELF_CONTAINED_DEDUPLICATED => decode_dump(
            &mut reader,
            &DumpLayout {
                shared_names: &[],
                deduplicated: true,
            },
        ),
        LABEL_SELF_CONTAINED_ZSTD => {
            let size = reader.u8()? as usize
                | (reader.u8()? as usize) << 8
                | (reader.u8()? as usize) << 16;
            let inner = decompress(reader.take(size)?, None)?;
            if inner.first() != Some(&LABEL_SELF_CONTAINED) {
                return Err(BlkError::new(
                    "compressed BLK does not contain a self-contained document",
                ));
            }
            decode_blk(&inner, None)
        }
        LABEL_SHARED_NAMES => {
            let context = require_shared(shared)?;
            decode_dump(
                &mut reader,
                &DumpLayout {
                    shared_names: context.names,
                    deduplicated: false,
                },
            )
        }
        LABEL_SHARED_NAMES_ZSTD => {
            let context = require_shared(shared)?;
            let length = reader.remaining();
            let body = decompress(reader.take(length)?, None)?;
            let mut inner = ByteReader::new(&body);
            decode_dump(
                &mut inner,
                &DumpLayout {
                    shared_names: context.names,
                    deduplicated: false,
                },
            )
        }
        LABEL_SHARED_NAMES_ZSTD_DICTIONARY => {
            let context = require_shared(shared)?;
            let dictionary = context
                .dictionary
                .ok_or_else(|| BlkError::new("this BLK needs the data pack's zstd dictionary"))?;
            let length = reader.remaining();
            let body = decompress(reader.take(length)?, Some(dictionary))?;
            let mut inner = ByteReader::new(&body);
            decode_dump(
                &mut inner,
                &DumpLayout {
                    shared_names: context.names,
                    deduplicated: false,
                },
            )
        }
        other => Err(BlkError::new(format!(
            "format label {other} is not a binary BLK (text BLK is not supported)"
        ))),
    }
}

/// Encode as a self-contained binary BLK, which the game accepts in every loading mode.
pub fn encode_blk(root: &BlkBlock) -> Result<Vec<u8>> {
    let mut writer = ByteWriter::new();
    writer.u8(LABEL_SELF_CONTAINED);
    encode_dump(&mut writer, root)?;
    Ok(writer.into_bytes())
}

pub fn decompress(data: &[u8], dictionary: Option<&[u8]>) -> Result<Vec<u8>> {
    match dictionary {
        Some(dictionary) => {
            let mut decoder = zstd::stream::Decoder::with_dictionary(data, dictionary)
                .map_err(|error| BlkError::new(format!("zstd decompression failed: {error}")))?;
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|error| BlkError::new(format!("zstd decompression failed: {error}")))?;
            Ok(out)
        }
        None => zstd::stream::decode_all(data)
            .map_err(|error| BlkError::new(format!("zstd decompression failed: {error}"))),
    }
}

fn require_shared<'s, 'd>(
    shared: Option<&'s SharedNameContext<'d>>,
) -> Result<&'s SharedNameContext<'d>> {
    shared.ok_or_else(|| {
        BlkError::new("this BLK uses the data pack's shared name map, which was not supplied")
    })
}
