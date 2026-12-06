//! Outer layer of a `.vromfs.bin` file.
//!
//! Layout:
//!   header      16 bytes: magic (`VRFs` | `VRFx`), platform, unpacked size, packed word
//!   ext header   8 bytes, only for `VRFx`: size (= 8), flags, version
//!   payload     compressed (zstd, obfuscated) or plain image bytes
//!   digest      16-byte MD5 of the unpacked image, absent for the "no check" pack type
//!   signature   0 or 256 trailing bytes
//!
//! The packed word is little-endian: top 6 bits are the pack type, low 26 bits the packed size.
//! Reading keeps everything except the image, so writing back reproduces the same container.

use md5::{Digest, Md5};

use crate::error::{Result, VromfsError};
use crate::obfuscation::toggle_obfuscation;

pub const SIGNATURE_SIZE: usize = 0x100;
const HEADER_SIZE: usize = 16;
const EXT_HEADER_SIZE: usize = 8;
const SIZE_MASK: u32 = 0x03ff_ffff;
const COMPRESSION_LEVEL: i32 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackType {
    ZstdNoCheck,
    Plain,
    Zstd,
}

impl PackType {
    pub fn from_bits(value: u32) -> Result<Self> {
        match value {
            0x10 => Ok(PackType::ZstdNoCheck),
            0x20 => Ok(PackType::Plain),
            0x30 => Ok(PackType::Zstd),
            other => Err(VromfsError::new(format!("unknown pack type {other:x}"))),
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            PackType::ZstdNoCheck => 0x10,
            PackType::Plain => 0x20,
            PackType::Zstd => 0x30,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Magic {
    VRFs,
    VRFx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extended {
    pub flags: u16,
    pub version: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerInfo {
    pub magic: Magic,
    pub platform: [u8; 4],
    pub pack_type: PackType,
    /// Extended header (`VRFx` only): flags and the four version bytes exactly as stored.
    pub extended: Option<Extended>,
    pub signature: Vec<u8>,
}

pub struct ParsedContainer {
    pub info: ContainerInfo,
    pub image: Vec<u8>,
}

pub fn parse_container(data: &[u8]) -> Result<ParsedContainer> {
    if data.len() < HEADER_SIZE {
        return Err(VromfsError::new("file too short for a container header"));
    }
    let magic = if data.starts_with(b"VRFs") {
        Magic::VRFs
    } else if data.starts_with(b"VRFx") {
        Magic::VRFx
    } else {
        return Err(VromfsError::new(format!(
            "unknown container magic {:?}",
            String::from_utf8_lossy(&data[0..4])
        )));
    };
    let mut platform = [0u8; 4];
    platform.copy_from_slice(&data[4..8]);
    let unpacked_size = u32::from_le_bytes(data[8..12].try_into().expect("4 bytes")) as usize;
    let packed_word = u32::from_le_bytes(data[12..16].try_into().expect("4 bytes"));
    let pack_type = PackType::from_bits(packed_word >> 26)?;
    let mut cursor = HEADER_SIZE;

    let mut extended = None;
    if magic == Magic::VRFx {
        let ext = data
            .get(cursor..cursor + EXT_HEADER_SIZE)
            .ok_or_else(|| VromfsError::new("file too short for the extended header"))?;
        let ext_size = u16::from_le_bytes(ext[0..2].try_into().expect("2 bytes"));
        if ext_size != EXT_HEADER_SIZE as u16 {
            return Err(VromfsError::new(format!(
                "unexpected extended header size {ext_size}"
            )));
        }
        let flags = u16::from_le_bytes(ext[2..4].try_into().expect("2 bytes"));
        let mut version = [0u8; 4];
        version.copy_from_slice(&ext[4..8]);
        extended = Some(Extended { flags, version });
        cursor += EXT_HEADER_SIZE;
    }

    let compressed = pack_type != PackType::Plain;
    let stored_size = if compressed {
        (packed_word & SIZE_MASK) as usize
    } else {
        unpacked_size
    };
    let stored = data.get(cursor..cursor + stored_size).ok_or_else(|| {
        VromfsError::new(format!(
            "payload ends at {}, file has {} bytes",
            cursor + stored_size,
            data.len()
        ))
    })?;

    let image = if compressed {
        let toggled = toggle_obfuscation(stored);
        let image = zstd::bulk::decompress(&toggled, unpacked_size)
            .map_err(|error| VromfsError::new(format!("payload decompression failed: {error}")))?;
        if image.len() != unpacked_size {
            return Err(VromfsError::new(format!(
                "image is {} bytes, header says {unpacked_size}",
                image.len()
            )));
        }
        image
    } else {
        stored.to_vec()
    };
    cursor += stored_size;

    if pack_type != PackType::ZstdNoCheck {
        let expected = data
            .get(cursor..cursor + 16)
            .ok_or_else(|| VromfsError::new("file ends before the image digest"))?;
        if md5(&image)[..] != expected[..] {
            return Err(VromfsError::new(
                "image MD5 does not match the container digest",
            ));
        }
        cursor += 16;
    }

    let signature = data[cursor..].to_vec();
    if !signature.is_empty() && signature.len() != SIGNATURE_SIZE {
        return Err(VromfsError::new(format!(
            "unexpected trailing data of {} bytes",
            signature.len()
        )));
    }
    Ok(ParsedContainer {
        info: ContainerInfo {
            magic,
            platform,
            pack_type,
            extended,
            signature,
        },
        image,
    })
}

/// Pack an image with the container settings it was read with. The signature tail is kept as read.
pub fn build_container(info: &ContainerInfo, image: &[u8]) -> Result<Vec<u8>> {
    let compressed = info.pack_type != PackType::Plain;
    let stored = if compressed {
        let packed = zstd::bulk::compress(image, COMPRESSION_LEVEL)
            .map_err(|error| VromfsError::new(format!("payload compression failed: {error}")))?;
        toggle_obfuscation(&packed)
    } else {
        image.to_vec()
    };
    if compressed && stored.len() > SIZE_MASK as usize {
        return Err(VromfsError::new(
            "compressed payload too large for the 26-bit size field",
        ));
    }

    let mut out = Vec::with_capacity(
        HEADER_SIZE
            + if info.magic == Magic::VRFx {
                EXT_HEADER_SIZE
            } else {
                0
            }
            + stored.len()
            + 16
            + info.signature.len(),
    );
    out.extend_from_slice(match info.magic {
        Magic::VRFs => &b"VRFs"[..],
        Magic::VRFx => &b"VRFx"[..],
    });
    out.extend_from_slice(&info.platform);
    out.extend_from_slice(&(image.len() as u32).to_le_bytes());
    let packed_word =
        (info.pack_type.bits() << 26) | if compressed { stored.len() as u32 } else { 0 };
    out.extend_from_slice(&packed_word.to_le_bytes());

    if info.magic == Magic::VRFx {
        out.extend_from_slice(&(EXT_HEADER_SIZE as u16).to_le_bytes());
        out.extend_from_slice(&info.extended.map_or(0, |ext| ext.flags).to_le_bytes());
        let version = info.extended.map_or([0u8; 4], |ext| ext.version);
        out.extend_from_slice(&version);
    }

    out.extend_from_slice(&stored);
    if info.pack_type != PackType::ZstdNoCheck {
        out.extend_from_slice(&md5(image));
    }
    out.extend_from_slice(&info.signature);
    Ok(out)
}

fn md5(data: &[u8]) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest);
    out
}
