//! A whole `.vromfs.bin` data pack: read it, change files, write it back.

use std::collections::BTreeMap;

use crate::container::{build_container, parse_container, ContainerInfo};
use crate::error::{Result, VromfsError};
use crate::image::{build_image, parse_image, ImageLayout};

pub struct Archive {
    pub container: ContainerInfo,
    pub layout: ImageLayout,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn read_archive(data: &[u8]) -> Result<Archive> {
    let parsed = parse_container(data)?;
    let image = parse_image(&parsed.image)?;
    Ok(Archive {
        container: parsed.info,
        layout: image.layout,
        files: image.files,
    })
}

pub fn write_archive(archive: &Archive) -> Result<Vec<u8>> {
    let image = build_image(archive.layout, &archive.files)?;
    build_container(&archive.container, &image)
}

/// Add or replace a file. The game lower-cases lookup paths, so stored paths must be lower case.
pub fn put_file(archive: &mut Archive, path: &str, content: Vec<u8>) -> Result<()> {
    if path != path.to_ascii_lowercase() {
        return Err(VromfsError::new(format!(
            "archive paths must be lower case: {path}"
        )));
    }
    if path.starts_with('/') || path.contains('\\') {
        return Err(VromfsError::new(format!(
            "archive paths are relative and use '/': {path}"
        )));
    }
    archive.files.insert(path.to_string(), content);
    Ok(())
}

pub fn get_file<'a>(archive: &'a Archive, path: &str) -> Result<&'a [u8]> {
    archive
        .files
        .get(path)
        .map(Vec::as_slice)
        .ok_or_else(|| VromfsError::new(format!("the data pack has no file {path}")))
}
