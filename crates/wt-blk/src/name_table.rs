//! The name table: every block and parameter name of a document, referenced by index.
//!
//! Layout (DagorEngine `blk_serialize.cpp`, `dblk::write_names_base` / `read_names_base`):
//!   varUint count
//!   varUint total byte size of the names            (only when count > 0)
//!   names, each UTF-8 and NUL-terminated
//!
//! Invalid UTF-8 is kept as raw bytes by [`BlkText`], so a document read and written back
//! preserves every byte.

use crate::byte_io::{ByteReader, ByteWriter};
use crate::error::{BlkError, Result};
use crate::text::BlkText;

pub fn read_name_table(reader: &mut ByteReader<'_>) -> Result<Vec<BlkText>> {
    let count = reader.var_uint()? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let size = reader.var_uint()? as usize;
    if count > size {
        return Err(BlkError::new(format!(
            "name table claims {count} names in {size} bytes"
        )));
    }
    let blob = reader.take(size)?;

    let mut names = Vec::with_capacity(count);
    let mut start = 0usize;
    while names.len() < count {
        let end = blob[start..]
            .iter()
            .position(|&byte| byte == 0)
            .map(|position| start + position)
            .ok_or_else(|| {
                BlkError::new(format!(
                    "name table ends after {} of {count} names",
                    names.len()
                ))
            })?;
        names.push(BlkText::from_bytes(blob[start..end].to_vec()));
        start = end + 1;
    }
    Ok(names)
}

pub fn write_name_table(writer: &mut ByteWriter, names: &[BlkText]) -> Result<()> {
    writer.var_uint(names.len() as u32);
    if names.is_empty() {
        return Ok(());
    }
    let total: usize = names.iter().map(|name| name.as_bytes().len() + 1).sum();
    let total =
        u32::try_from(total).map_err(|_| BlkError::new("name table is larger than 4 GiB"))?;
    writer.var_uint(total);
    for name in names {
        if name.as_bytes().contains(&0) {
            return Err(BlkError::new("a name cannot contain a NUL character"));
        }
        writer.bytes(name.as_bytes());
        writer.u8(0);
    }
    Ok(())
}
