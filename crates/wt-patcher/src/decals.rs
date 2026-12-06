//! Decal and skin indexes stored in `char.vromfs.bin`, for a game copy that has no decal source
//! from the player: every decal of the stock list shows one of the client's built-in decal
//! textures as a placeholder.
//!
//! The client loads the indexes from the mounted packs
//! (`dldata/downloadable_decals.blk` and `dldata/downloadable_skins.blk`) when the setting
//! `debug{ dldataAllowVromIndex:b }` allows it, and registers each entry as the managed texture
//! `<lod0>*?<texProps_lod0>`; the texture manager drops everything after the last `?`, so
//! `lod0 "star"` resolves to the stock `star*` texture in `content/base/res/decals.dxp.bin`.
//! `config/decals.blk` is laid over the index afterwards and supplies the category, aspect
//! ratio, price and unlock data, so the index only adds textures.

use wt_blk::{empty_block, encode_blk, BlkBlock, BlkParam, BlkText, BlkValue};

use crate::error::{PatcherError, Result};
use crate::pack_edit::AddedFile;

pub const DECALS_CONFIG_PATH: &str = "config/decals.blk";
pub const SKINS_INDEX_PATH: &str = "dldata/downloadable_skins.blk";
pub const DECALS_INDEX_PATH: &str = "dldata/downloadable_decals.blk";

/// Built-in decal textures of the stock client (`decals.dxp.bin`: lang, panther, star).
const SQUARE_PLACEHOLDER: (&str, u16, u16) = ("star", 512, 512);
const WIDE_PLACEHOLDER: (&str, u16, u16) = ("panther", 512, 256);
/// Decals at least this much wider than tall use the wide placeholder.
const WIDE_ASPECT_RATIO: f32 = 1.5;

const DDSX_HEADER_BYTES: usize = 32;
const DDSX_MAGIC: u32 = 0x7853_4444; // "DDSx"
const DDSX_DXT5_FOURCC: u32 = 0x3554_5844; // "DXT5"
const DDSX_UNPACKED_FLAGS: u32 = 0x0000_0044;
const DDSX_QUALITY_WORD: u16 = 0x7401;
const DXT5_BLOCK_BYTES: u32 = 16;

pub struct OfflineDecalIndex {
    pub files: Vec<AddedFile>,
    pub decals: usize,
}

/// The two index files, built from the decal list of `config/decals.blk`.
pub fn offline_decal_index(decals_config: &BlkBlock) -> Result<OfflineDecalIndex> {
    let square = texture_params(SQUARE_PLACEHOLDER);
    let wide = texture_params(WIDE_PLACEHOLDER);
    let index = BlkBlock {
        name: BlkText::new(),
        params: Vec::new(),
        blocks: decals_config
            .blocks
            .iter()
            .map(|decal| BlkBlock {
                name: decal.name.clone(),
                params: if aspect_ratio(decal) >= WIDE_ASPECT_RATIO {
                    wide.clone()
                } else {
                    square.clone()
                },
                blocks: Vec::new(),
            })
            .collect(),
    };

    let skins = encode_blk(&empty_block("")).map_err(|error| {
        PatcherError::format(format!("cannot encode {SKINS_INDEX_PATH}: {error}"))
    })?;
    let decals = encode_blk(&index).map_err(|error| {
        PatcherError::format(format!("cannot encode {DECALS_INDEX_PATH}: {error}"))
    })?;
    Ok(OfflineDecalIndex {
        files: vec![
            AddedFile {
                path: SKINS_INDEX_PATH.to_string(),
                content: skins,
            },
            AddedFile {
                path: DECALS_INDEX_PATH.to_string(),
                content: decals,
            },
        ],
        decals: index.blocks.len(),
    })
}

fn aspect_ratio(decal: &BlkBlock) -> f32 {
    match decal
        .params
        .iter()
        .find(|param| param.name == "aspect_ratio")
        .map(|param| &param.value)
    {
        Some(BlkValue::Real(value)) if value.is_finite() && *value > 0.0 => *value,
        _ => 1.0,
    }
}

fn texture_params((name, width, height): (&str, u16, u16)) -> Vec<BlkParam> {
    let header = ddsx_dxt5_header(width, height);
    vec![
        BlkParam::new("hdr0", BlkValue::String(header.clone().into())),
        BlkParam::new("lod0", BlkValue::String(name.into())),
        BlkParam::new("hdr1", BlkValue::String(header.into())),
        BlkParam::new("lod1", BlkValue::String(name.into())),
    ]
}

/// Base64 of the 32-byte Dagor `ddsx::Header` of an unpacked DXT5 texture, the layout `hdr0`
/// and `hdr1` carry; the client decodes it only when the texture is not registered.
fn ddsx_dxt5_header(width: u16, height: u16) -> String {
    base64(&ddsx_dxt5_header_bytes(width, height))
}

fn ddsx_dxt5_header_bytes(width: u16, height: u16) -> [u8; DDSX_HEADER_BYTES] {
    let mut header = [0u8; DDSX_HEADER_BYTES];
    header[0..4].copy_from_slice(&DDSX_MAGIC.to_le_bytes());
    header[4..8].copy_from_slice(&DDSX_DXT5_FOURCC.to_le_bytes());
    header[8..12].copy_from_slice(&DDSX_UNPACKED_FLAGS.to_le_bytes());
    header[12..14].copy_from_slice(&width.to_le_bytes());
    header[14..16].copy_from_slice(&height.to_le_bytes());

    let mut w = u32::from(width);
    let mut h = u32::from(height);
    let mut levels = 0u8;
    let mut mem_size = 0u32;
    loop {
        levels += 1;
        mem_size += w.div_ceil(4) * h.div_ceil(4) * DXT5_BLOCK_BYTES;
        if w == 1 && h == 1 {
            break;
        }
        w = (w >> 1).max(1);
        h = (h >> 1).max(1);
    }
    header[16] = levels;
    header[22..24].copy_from_slice(&DDSX_QUALITY_WORD.to_le_bytes());
    header[24..28].copy_from_slice(&mem_size.to_le_bytes());
    header
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(chunk.get(1).copied().unwrap_or(0));
        let third = u32::from(chunk.get(2).copied().unwrap_or(0));
        let bits = (first << 16) | (second << 8) | third;
        encoded.push(TABLE[(bits >> 18) as usize & 63] as char);
        encoded.push(TABLE[(bits >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            encoded.push(TABLE[(bits >> 6) as usize & 63] as char);
        } else {
            encoded.push('=');
        }
        if chunk.len() > 2 {
            encoded.push(TABLE[bits as usize & 63] as char);
        } else {
            encoded.push('=');
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::decode_blk;

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn index_uses_wide_placeholder_for_wide_decals() {
        let mut decals = BlkBlock::new("");
        let mut square = BlkBlock::new("square_decal");
        square
            .params
            .push(BlkParam::new("aspect_ratio", BlkValue::Real(1.0)));
        let mut wide = BlkBlock::new("wide_decal");
        wide.params
            .push(BlkParam::new("aspect_ratio", BlkValue::Real(2.0)));
        decals.blocks.push(square);
        decals.blocks.push(wide);

        let index = offline_decal_index(&decals).unwrap();
        assert_eq!(index.decals, 2);
        assert_eq!(index.files.len(), 2);
        assert_eq!(index.files[0].path, SKINS_INDEX_PATH);
        assert_eq!(index.files[1].path, DECALS_INDEX_PATH);

        let root = decode_blk(&index.files[1].content, None).unwrap();
        assert!(root.params.is_empty());
        assert_eq!(root.blocks.len(), 2);
        assert_eq!(root.blocks[0].name, "square_decal");
        assert_eq!(root.blocks[1].name, "wide_decal");
        assert_eq!(root.blocks[0].params[1].name, "lod0");
        assert_eq!(
            root.blocks[0].params[1].value,
            BlkValue::String("star".into())
        );
        assert_eq!(
            root.blocks[1].params[1].value,
            BlkValue::String("panther".into())
        );

        let header = match &root.blocks[0].params[0].value {
            BlkValue::String(text) => text.clone(),
            other => panic!("hdr0 is a string, got {other:?}"),
        };
        assert_eq!(header.as_str().unwrap().len(), 44);
        assert!(header.as_str().unwrap().ends_with('='));

        let header = ddsx_dxt5_header_bytes(512, 512);
        assert_eq!(&header[0..4], &DDSX_MAGIC.to_le_bytes());
        assert_eq!(&header[4..8], &DDSX_DXT5_FOURCC.to_le_bytes());
        assert_eq!(&header[12..14], &512u16.to_le_bytes());
        assert_eq!(&header[14..16], &512u16.to_le_bytes());
        assert_eq!(header[16], 10);
        assert_eq!(
            u32::from_le_bytes(header[24..28].try_into().unwrap()),
            349552
        );
    }
}
