//! Inner image of a `.vromfs.bin`: the file table and file data.
//!
//! Layout (every block aligned to 16 bytes):
//!   0x00  names header:   u32 offset of the name-offset table, u32 file count
//!   0x10  data header:    u32 offset of the data table, u32 file count
//!   0x20  digest header:  u64 end, u64 begin          (only when names offset == 0x30; begin
//!                         exceeds 16 bits in large packs such as `ui/images.vromfs.bin`)
//!         name offsets:   count x u64, each pointing at a NUL-terminated path
//!         names
//!         data table:     count x 16 bytes: u32 offset, u32 size, 8 bytes padding
//!         digests:        count x 20-byte SHA-1        (only when digest begin != 0)
//!         file data
//!
//! The game binary-searches the full path bytes, so entries are sorted by their UTF-8 bytes,
//! with the shared name map "nm" (stored as "\xff?nm") last.

use std::collections::BTreeMap;

use sha1::{Digest, Sha1};

use crate::error::{Result, VromfsError};

pub const NAME_MAP_PATH: &str = "nm";
const NAME_MAP_STORED: [u8; 4] = [0xff, 0x3f, 0x6e, 0x6d];
const ALIGN: usize = 16;
const DIGEST_SIZE: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageLayout {
    pub has_digest_header: bool,
    pub has_digests: bool,
}

pub struct ParsedImage {
    pub layout: ImageLayout,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn parse_image(image: &[u8]) -> Result<ParsedImage> {
    if image.len() < 0x20 {
        return Err(VromfsError::new("image is too short for its header"));
    }
    let names_offset = read_u32(image, 0x00)? as usize;
    let count = read_u32(image, 0x04)? as usize;
    let data_offset = read_u32(image, 0x10)? as usize;
    if read_u32(image, 0x14)? as usize != count {
        return Err(VromfsError::new("name count differs from data count"));
    }
    let has_digest_header = names_offset == 0x30;
    let digests_begin = if has_digest_header {
        read_u64(image, 0x28)? as usize
    } else {
        0
    };

    let mut files = BTreeMap::new();
    for index in 0..count {
        let name_offset = read_u64(
            image,
            names_offset
                .checked_add(index.checked_mul(8).ok_or_else(overflow)?)
                .ok_or_else(overflow)?,
        )? as usize;
        let path = read_name(image, name_offset)?;

        let record = data_offset
            .checked_add(index.checked_mul(ALIGN).ok_or_else(overflow)?)
            .ok_or_else(overflow)?;
        let offset = read_u32(image, record)? as usize;
        let size = read_u32(image, record.checked_add(4).ok_or_else(overflow)?)? as usize;
        let content = slice(image, offset, size)?.to_vec();

        if digests_begin != 0 {
            let digest_offset = digests_begin
                .checked_add(index.checked_mul(DIGEST_SIZE).ok_or_else(overflow)?)
                .ok_or_else(overflow)?;
            let expected = slice(image, digest_offset, DIGEST_SIZE)?;
            if sha1(&content)[..] != expected[..] {
                return Err(VromfsError::new(format!("SHA-1 mismatch for {path}")));
            }
        }
        files.insert(path, content);
    }

    Ok(ParsedImage {
        layout: ImageLayout {
            has_digest_header,
            has_digests: digests_begin != 0,
        },
        files,
    })
}

pub fn build_image(layout: ImageLayout, files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    if layout.has_digests && !layout.has_digest_header {
        return Err(VromfsError::new("digests require the digest header"));
    }
    let paths = sorted_paths(files);
    let count = paths.len();
    let names_offset: usize = if layout.has_digest_header { 0x30 } else { 0x20 };
    let names_blob_offset = names_offset
        .checked_add(aligned(8usize.checked_mul(count).ok_or_else(overflow)?))
        .ok_or_else(overflow)?;

    let mut encoded_names = Vec::with_capacity(count);
    let mut name_offsets = Vec::with_capacity(count);
    let mut names_size = 0usize;
    for path in &paths {
        let encoded = if path.as_str() == NAME_MAP_PATH {
            NAME_MAP_STORED.to_vec()
        } else {
            path.as_bytes().to_vec()
        };
        name_offsets.push(
            names_blob_offset
                .checked_add(names_size)
                .ok_or_else(overflow)?,
        );
        names_size = names_size
            .checked_add(encoded.len() + 1)
            .ok_or_else(overflow)?;
        encoded_names.push(encoded);
    }
    let data_table_offset = names_blob_offset
        .checked_add(aligned(names_size))
        .ok_or_else(overflow)?;
    let digests_offset = data_table_offset
        .checked_add(ALIGN.checked_mul(count).ok_or_else(overflow)?)
        .ok_or_else(overflow)?;
    let first_data_offset = digests_offset
        .checked_add(if layout.has_digests {
            aligned(DIGEST_SIZE.checked_mul(count).ok_or_else(overflow)?)
        } else {
            0
        })
        .ok_or_else(overflow)?;

    let mut data_offsets = Vec::with_capacity(count);
    let mut data_size = 0usize;
    for path in &paths {
        data_offsets.push(
            first_data_offset
                .checked_add(data_size)
                .ok_or_else(overflow)?,
        );
        let content = files
            .get(path)
            .ok_or_else(|| VromfsError::new(format!("missing file {path}")))?;
        data_size = data_size
            .checked_add(aligned(content.len()))
            .ok_or_else(overflow)?;
    }

    let total = first_data_offset
        .checked_add(data_size)
        .ok_or_else(overflow)?;
    let mut out = vec![0u8; total];
    put_u32(&mut out, 0x00, names_offset as u32);
    put_u32(&mut out, 0x04, count as u32);
    put_u32(&mut out, 0x10, data_table_offset as u32);
    put_u32(&mut out, 0x14, count as u32);
    if layout.has_digest_header {
        let (begin, end) = if layout.has_digests {
            (
                digests_offset,
                digests_offset
                    .checked_add(DIGEST_SIZE.checked_mul(count).ok_or_else(overflow)?)
                    .ok_or_else(overflow)?,
            )
        } else {
            (0, first_data_offset)
        };
        put_u64(&mut out, 0x20, end as u64);
        put_u64(&mut out, 0x28, begin as u64);
    }

    for (index, path) in paths.iter().enumerate() {
        put_u64(
            &mut out,
            names_offset + index * 8,
            name_offsets[index] as u64,
        );
        let name_start = name_offsets[index];
        let name_end = name_start + encoded_names[index].len();
        out[name_start..name_end].copy_from_slice(&encoded_names[index]);

        let content = files
            .get(path)
            .ok_or_else(|| VromfsError::new(format!("missing file {path}")))?;
        let record = data_table_offset + index * ALIGN;
        put_u32(&mut out, record, data_offsets[index] as u32);
        put_u32(&mut out, record + 4, content.len() as u32);
        if layout.has_digests {
            let digest_offset = digests_offset + index * DIGEST_SIZE;
            out[digest_offset..digest_offset + DIGEST_SIZE].copy_from_slice(&sha1(content));
        }
        let start = data_offsets[index];
        out[start..start + content.len()].copy_from_slice(content);
    }
    Ok(out)
}

/// File order the game expects: byte-wise path order, name map last.
pub fn sorted_paths(files: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut paths: Vec<String> = files
        .keys()
        .filter(|path| path.as_str() != NAME_MAP_PATH)
        .cloned()
        .collect();
    paths.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    if files.contains_key(NAME_MAP_PATH) {
        paths.push(NAME_MAP_PATH.to_string());
    }
    paths
}

fn read_name(image: &[u8], offset: usize) -> Result<String> {
    let tail = image
        .get(offset..)
        .ok_or_else(|| VromfsError::new(format!("file name at {offset} is out of bounds")))?;
    let end = tail
        .iter()
        .position(|&byte| byte == 0)
        .ok_or_else(|| VromfsError::new(format!("file name at {offset} is not terminated")))?;
    let raw = &tail[..end];
    if raw == &NAME_MAP_STORED[..] {
        Ok(NAME_MAP_PATH.to_string())
    } else {
        Ok(String::from_utf8_lossy(raw).into_owned())
    }
}

fn aligned(size: usize) -> usize {
    size.div_ceil(ALIGN) * ALIGN
}

fn overflow() -> VromfsError {
    VromfsError::new("image offset arithmetic overflowed")
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        slice(data, offset, 4)?.try_into().expect("4 bytes"),
    ))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        slice(data, offset, 8)?.try_into().expect("8 bytes"),
    ))
}

fn put_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn slice(data: &[u8], offset: usize, length: usize) -> Result<&[u8]> {
    data.get(offset..offset.checked_add(length).ok_or_else(overflow)?)
        .ok_or_else(|| {
            VromfsError::new(format!(
                "range {offset}..{} is out of bounds ({} bytes)",
                offset.saturating_add(length),
                data.len()
            ))
        })
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut hasher = Sha1::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 20];
    out.copy_from_slice(&digest);
    out
}
