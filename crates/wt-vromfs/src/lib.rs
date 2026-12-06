//! The game's `.vromfs.bin` data packs. Two layers:
//! - container (`container.rs`): header, zstd compression with a small XOR obfuscation, an MD5
//!   of the inner image, and a 256-byte signature tail;
//! - image (`image.rs`): the file table (names, offsets, optional SHA-1 digests) and file data.
//!
//! Ported from WT-Offline `packages/vromfs` (AGPL-3.0-or-later).

pub mod archive;
pub mod container;
pub mod error;
pub mod image;
pub mod obfuscation;

pub use archive::{get_file, put_file, read_archive, write_archive, Archive};
pub use container::{
    build_container, parse_container, ContainerInfo, Extended, Magic, PackType, ParsedContainer,
    SIGNATURE_SIZE,
};
pub use error::{Result, VromfsError};
pub use image::{build_image, parse_image, sorted_paths, ImageLayout, ParsedImage, NAME_MAP_PATH};
pub use obfuscation::toggle_obfuscation;
