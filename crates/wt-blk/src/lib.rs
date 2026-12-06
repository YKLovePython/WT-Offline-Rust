//! BLK documents, the data format of the Dagor engine: decode the binary forms found in the
//! game's data packs, keep every value's type, and encode a self-contained binary document
//! the game accepts.
//!
//! Format source: DagorEngine `prog/engine/ioSys/dataBlock/` (BSD-3).
//! Ported from WT-Offline `packages/blk` (AGPL-3.0-or-later).

pub mod byte_io;
pub mod dump;
pub mod error;
pub mod format;
pub mod model;
pub mod name_table;
pub mod param_types;
pub mod param_values;
pub mod shared_name_map;
pub mod stable_guid;
pub mod text;
pub mod text_format;
pub mod tree;

pub use error::{BlkError, Result};
pub use format::{
    decode_blk, encode_blk, SharedNameContext, LABEL_SELF_CONTAINED,
    LABEL_SELF_CONTAINED_DEDUPLICATED, LABEL_SELF_CONTAINED_ZSTD, LABEL_SHARED_NAMES,
    LABEL_SHARED_NAMES_ZSTD, LABEL_SHARED_NAMES_ZSTD_DICTIONARY,
};
pub use model::{empty_block, BlkBlock, BlkParam, BlkValue};
pub use shared_name_map::{parse_shared_name_map, SharedNameMap};
pub use stable_guid::{single_vehicle_pack_id, stable_guid};
pub use text::BlkText;
pub use text_format::format_blk_text;
pub use tree::{
    append_param, ensure_block, find_block, find_block_mut, find_param, find_param_mut, set_param,
    visit_params,
};
