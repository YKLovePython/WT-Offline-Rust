//! Write a verified plan into a copy of the executable's bytes. The bytes seen when planning
//! are checked again right before each write, so a plan made against other bytes is refused
//! instead of landing half applied. The input is never modified.

use crate::error::{Error, Result};
use crate::pattern::format_bytes;
use crate::plan::PlannedWrite;

pub fn apply_writes(data: &[u8], writes: &[PlannedWrite]) -> Result<Vec<u8>> {
    let mut patched = data.to_vec();
    let mut sorted: Vec<&PlannedWrite> = writes.iter().collect();
    sorted.sort_by_key(|write| write.file_offset);

    for write in sorted {
        let end = write
            .file_offset
            .checked_add(write.original.len())
            .ok_or_else(|| {
                Error::verify(format!("{}: the write offset overflows", write.patch_id))
            })?;
        let actual = patched.get(write.file_offset..end).ok_or_else(|| {
            Error::verify(format!(
                "{}: bytes at file offset 0x{:x} run past the end of the file; nothing was written",
                write.patch_id, write.file_offset
            ))
        })?;
        if actual != write.original.as_slice() {
            return Err(Error::verify(format!(
                "{}: bytes at file offset 0x{:x} are {}, expected {}; nothing was written",
                write.patch_id,
                write.file_offset,
                format_bytes(actual),
                format_bytes(&write.original)
            )));
        }
        patched[write.file_offset..end].copy_from_slice(&write.payload);
    }
    Ok(patched)
}
