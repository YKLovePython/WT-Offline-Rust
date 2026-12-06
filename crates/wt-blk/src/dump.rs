//! Decode and encode the body of a binary BLK (after the format label).
//!
//! Layout (DagorEngine `blk_serialize.cpp`, `DataBlock::loadFromBinDump`):
//!   name table                     this document's own names (name_table.rs)
//!   varUint block count
//!   varUint parameter count
//!   varUint complex-data size
//!   complex data                   strings and values too large to store inline
//!   parameter records              8 bytes each, every block's parameters in block order
//!   block records, one per block in breadth-first order (block 0 is the root):
//!     varUint name index + 1       0 for the root
//!     varUint parameter count
//!     varUint sub-block count
//!     varUint first sub-block      only when the sub-block count is not 0
//!     varUint first parameter      only in the deduplicated variant, and only with parameters
//!
//! Name indices count the shared name map (if any) first, then this document's own names.

use std::collections::HashMap;

use crate::byte_io::{ByteReader, ByteWriter};
use crate::error::{BlkError, Result};
use crate::model::{BlkBlock, BlkParam, BlkValue};
use crate::name_table::{read_name_table, write_name_table};
use crate::param_values::{
    append_complex, append_string, decode_value, encode_inline, stores_inline, DecodeContext,
};
use crate::text::BlkText;

const PARAM_RECORD_SIZE: usize = 8;
const MAX_NAMES: usize = 0xff_ffff;
const MAX_CHILDREN: usize = 0xffff;
const MAX_DEPTH: usize = 1024;

pub struct DumpLayout<'a> {
    /// Names from the data pack's shared name map; empty for a self-contained document.
    pub shared_names: &'a [BlkText],
    /// Block records carry an explicit first-parameter index.
    pub deduplicated: bool,
}

#[derive(Debug, Clone, Copy)]
struct BlockRecord {
    name_index: Option<usize>,
    first_param: usize,
    param_count: usize,
    first_block: usize,
    block_count: usize,
}

pub fn decode_dump(reader: &mut ByteReader<'_>, layout: &DumpLayout<'_>) -> Result<BlkBlock> {
    let mut names = layout.shared_names.to_vec();
    names.extend(read_name_table(reader)?);

    let block_count = reader.var_uint()? as usize;
    let param_count = reader.var_uint()? as usize;
    let complex_size = reader.var_uint()? as usize;
    if block_count == 0 {
        return Err(BlkError::new("a BLK document has at least the root block"));
    }

    let complex = reader.take(complex_size)?;
    let record_bytes = param_count
        .checked_mul(PARAM_RECORD_SIZE)
        .ok_or_else(|| BlkError::new("parameter count overflows"))?;
    let param_bytes = reader.take(record_bytes)?;
    let params = decode_params(
        param_bytes,
        &DecodeContext {
            names: &names,
            complex,
        },
    )?;

    let records = read_block_records(
        reader,
        block_count,
        params.len(),
        names.len(),
        layout.deduplicated,
    )?;
    assemble_tree(0, &records, &params, &names, 0)
}

fn decode_params(records: &[u8], context: &DecodeContext<'_>) -> Result<Vec<BlkParam>> {
    let mut params = Vec::with_capacity(records.len() / PARAM_RECORD_SIZE);
    for chunk in records.chunks_exact(PARAM_RECORD_SIZE) {
        let header = u32::from_le_bytes(chunk[0..4].try_into().expect("4 bytes"));
        let name_index = (header & 0x00ff_ffff) as usize;
        let name = context.names.get(name_index).ok_or_else(|| {
            BlkError::new(format!(
                "parameter {} refers to name {name_index}, table has {}",
                params.len(),
                context.names.len()
            ))
        })?;
        let value = u32::from_le_bytes(chunk[4..8].try_into().expect("4 bytes"));
        params.push(BlkParam {
            name: name.clone(),
            value: decode_value((header >> 24) as u8, value, context)?,
        });
    }
    Ok(params)
}

fn read_block_records(
    reader: &mut ByteReader<'_>,
    block_count: usize,
    param_count: usize,
    name_count: usize,
    deduplicated: bool,
) -> Result<Vec<BlockRecord>> {
    let mut records = Vec::with_capacity(block_count);
    let mut next_first_block = 1usize;
    let mut next_param = 0usize;

    for index in 0..block_count {
        let name_index_plus_one = reader.var_uint()? as usize;
        let own_params = reader.var_uint()? as usize;
        let own_blocks = reader.var_uint()? as usize;
        let first_block = if own_blocks != 0 {
            reader.var_uint()? as usize
        } else {
            0
        };
        let first_param = if deduplicated {
            if own_params != 0 {
                reader.var_uint()? as usize
            } else {
                0
            }
        } else {
            next_param
        };

        if name_index_plus_one > name_count {
            return Err(BlkError::new(format!(
                "block {index} refers to name {}, table has {name_count}",
                name_index_plus_one.saturating_sub(1)
            )));
        }
        if own_blocks != 0
            && (first_block != next_first_block
                || first_block
                    .checked_add(own_blocks)
                    .map_or(true, |end| end > block_count))
        {
            return Err(BlkError::new(format!(
                "block {index} has an inconsistent sub-block range"
            )));
        }
        if first_param
            .checked_add(own_params)
            .map_or(true, |end| end > param_count)
        {
            return Err(BlkError::new(format!(
                "block {index} has an inconsistent parameter range"
            )));
        }

        records.push(BlockRecord {
            name_index: if name_index_plus_one != 0 {
                Some(name_index_plus_one - 1)
            } else {
                None
            },
            first_param,
            param_count: own_params,
            first_block,
            block_count: own_blocks,
        });
        next_first_block += own_blocks;
        if !deduplicated {
            next_param += own_params;
        }
    }
    if next_first_block != block_count {
        return Err(BlkError::new(format!(
            "{} block(s) are unreachable from the root",
            block_count.saturating_sub(next_first_block)
        )));
    }
    Ok(records)
}

fn assemble_tree(
    index: usize,
    records: &[BlockRecord],
    params: &[BlkParam],
    names: &[BlkText],
    depth: usize,
) -> Result<BlkBlock> {
    if depth > MAX_DEPTH {
        return Err(BlkError::new("BLK block tree is nested too deeply"));
    }
    let record = records
        .get(index)
        .ok_or_else(|| BlkError::new(format!("block {index} is out of range")))?;
    let name = match record.name_index {
        Some(name_index) => names.get(name_index).cloned().ok_or_else(|| {
            BlkError::new(format!(
                "block {index} refers to name {name_index}, table has {}",
                names.len()
            ))
        })?,
        None => BlkText::new(),
    };
    let param_end = record
        .first_param
        .checked_add(record.param_count)
        .ok_or_else(|| BlkError::new(format!("block {index} parameter range overflows")))?;
    let own_params = params
        .get(record.first_param..param_end)
        .ok_or_else(|| BlkError::new(format!("block {index} parameter range is out of bounds")))?
        .to_vec();

    let block_end = record
        .first_block
        .checked_add(record.block_count)
        .ok_or_else(|| BlkError::new(format!("block {index} sub-block range overflows")))?;
    if block_end > records.len() {
        return Err(BlkError::new(format!(
            "block {index} sub-block range is out of bounds"
        )));
    }
    let mut blocks = Vec::with_capacity(record.block_count);
    for child in record.first_block..block_end {
        blocks.push(assemble_tree(child, records, params, names, depth + 1)?);
    }

    Ok(BlkBlock {
        name,
        params: own_params,
        blocks,
    })
}

/// Encode a block tree as the body of a self-contained binary BLK (no shared name map, no
/// deduplication). Strings go into the complex-data area first, then, after aligning to
/// 4 bytes, the other values too large to store inline. The order follows DagorEngine's
/// `DataBlock::saveToBinStreamWithoutNames`.
pub fn encode_dump(writer: &mut ByteWriter, root: &BlkBlock) -> Result<()> {
    let order = breadth_first(root);
    let params: Vec<&BlkParam> = order.iter().flat_map(|block| block.params.iter()).collect();
    let names = collect_names(&order)?;
    let mut complex = ByteWriter::new();
    let values = encode_values(&params, &mut complex)?;

    write_name_table(writer, &names.list)?;
    writer.var_uint(u32::try_from(order.len()).map_err(|_| BlkError::new("too many blocks"))?);
    writer.var_uint(u32::try_from(params.len()).map_err(|_| BlkError::new("too many parameters"))?);
    writer.var_uint(
        u32::try_from(complex.len())
            .map_err(|_| BlkError::new("complex data is larger than 4 GiB"))?,
    );
    writer.bytes(complex.as_slice());

    for (param, value) in params.iter().zip(values.iter()) {
        let name_index = names.index_of(&param.name)?;
        let type_id = crate::param_types::ParamType::from_value(&param.value).id() as u32;
        writer.u32((name_index as u32) | (type_id << 24));
        writer.u32(*value);
    }

    let mut next_first_block = 1usize;
    for (index, block) in order.iter().enumerate() {
        if block.params.len() > MAX_CHILDREN || block.blocks.len() > MAX_CHILDREN {
            return Err(BlkError::new(format!(
                "block \"{}\" has more than {MAX_CHILDREN} parameters or sub-blocks",
                block.name
            )));
        }
        let name_field = if index == 0 {
            0
        } else {
            names.index_of(&block.name)? as u32 + 1
        };
        writer.var_uint(name_field);
        writer.var_uint(block.params.len() as u32);
        writer.var_uint(block.blocks.len() as u32);
        if !block.blocks.is_empty() {
            writer.var_uint(
                u32::try_from(next_first_block).map_err(|_| BlkError::new("too many blocks"))?,
            );
            next_first_block += block.blocks.len();
        }
    }
    Ok(())
}

fn breadth_first(root: &BlkBlock) -> Vec<&BlkBlock> {
    let mut order = vec![root];
    let mut index = 0;
    while index < order.len() {
        let node = order[index];
        for child in &node.blocks {
            order.push(child);
        }
        index += 1;
    }
    order
}

fn encode_values(params: &[&BlkParam], complex: &mut ByteWriter) -> Result<Vec<u32>> {
    let mut values = vec![0u32; params.len()];
    for (index, param) in params.iter().enumerate() {
        if let BlkValue::String(text) = &param.value {
            values[index] = append_string(complex, text)?;
        }
    }
    let mut aligned = false;
    for (index, param) in params.iter().enumerate() {
        if matches!(param.value, BlkValue::String(_)) {
            continue;
        }
        if stores_inline(&param.value) {
            values[index] = encode_inline(&param.value)?;
            continue;
        }
        if !aligned {
            complex.align(4);
            aligned = true;
        }
        values[index] = append_complex(complex, &param.value)?;
    }
    Ok(values)
}

struct NameIndex {
    list: Vec<BlkText>,
    indices: HashMap<BlkText, usize>,
}

impl NameIndex {
    fn new() -> Self {
        Self {
            list: Vec::new(),
            indices: HashMap::new(),
        }
    }

    fn add(&mut self, name: &BlkText) -> Result<()> {
        if self.indices.contains_key(name) {
            return Ok(());
        }
        if self.list.len() >= MAX_NAMES {
            return Err(BlkError::new(format!(
                "more than {MAX_NAMES} distinct names"
            )));
        }
        self.indices.insert(name.clone(), self.list.len());
        self.list.push(name.clone());
        Ok(())
    }

    fn index_of(&self, name: &BlkText) -> Result<usize> {
        self.indices
            .get(name)
            .copied()
            .ok_or_else(|| BlkError::new(format!("name \"{name}\" was not collected")))
    }
}

fn collect_names(order: &[&BlkBlock]) -> Result<NameIndex> {
    let mut names = NameIndex::new();
    for (index, block) in order.iter().enumerate() {
        if index != 0 {
            // The root's name is not part of the table; only non-root blocks are named.
            names.add(&block.name)?;
        }
        for param in &block.params {
            names.add(&param.name)?;
        }
    }
    Ok(names)
}
