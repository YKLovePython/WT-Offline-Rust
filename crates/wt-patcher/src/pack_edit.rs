//! Rebuild a data pack with some of its BLK documents edited and, optionally, new files added.
//! Every other file of the pack is kept byte for byte. Edited documents are stored self-contained
//! (they no longer depend on the pack's shared name map), which the game accepts in every loading
//! mode.

use wt_blk::{decode_blk, encode_blk, parse_shared_name_map, BlkBlock, BlkText, SharedNameContext};
use wt_vromfs::{get_file, put_file, read_archive, write_archive, Archive, NAME_MAP_PATH};

use crate::error::{PatcherError, Result};

/// One BLK document of the pack and the change to make to it.
pub struct BlkEdit<'a> {
    pub path: &'a str,
    pub edit: &'a mut dyn FnMut(&mut BlkBlock) -> Result<()>,
}

/// A file the stock pack does not have, stored as is.
pub struct AddedFile {
    pub path: String,
    pub content: Vec<u8>,
}

pub fn edit_pack_blks(
    stock_pack: &[u8],
    edits: &mut [BlkEdit<'_>],
    added: &[AddedFile],
) -> Result<Vec<u8>> {
    let mut archive = read_archive(stock_pack)?;
    let dictionary = find_dictionary(&archive)?;
    let names = shared_names(&archive, dictionary.as_deref())?;

    for edit in edits.iter_mut() {
        let block_bytes = archive
            .files
            .get(edit.path)
            .ok_or_else(|| PatcherError::edit(format!("the data pack has no file {}", edit.path)))?
            .clone();
        let context = SharedNameContext {
            names: &names,
            dictionary: dictionary.as_deref(),
        };
        let mut root = decode_blk(&block_bytes, Some(&context))
            .map_err(|error| PatcherError::format(format!("{}: {error}", edit.path)))?;
        (edit.edit)(&mut root)?;
        let encoded = encode_blk(&root)
            .map_err(|error| PatcherError::format(format!("{}: {error}", edit.path)))?;
        put_file(&mut archive, edit.path, encoded)?;
    }

    for file in added {
        if archive.files.contains_key(&file.path) {
            return Err(PatcherError::edit(format!(
                "the data pack already has {}",
                file.path
            )));
        }
        put_file(&mut archive, &file.path, file.content.clone())?;
    }

    Ok(write_archive(&archive)?)
}

/// Read one BLK document of a pack without changing anything.
pub fn read_pack_blk(stock_pack: &[u8], path: &str) -> Result<BlkBlock> {
    let archive = read_archive(stock_pack)?;
    let dictionary = find_dictionary(&archive)?;
    let names = shared_names(&archive, dictionary.as_deref())?;
    let bytes = get_file(&archive, path)?;
    let context = SharedNameContext {
        names: &names,
        dictionary: dictionary.as_deref(),
    };
    decode_blk(bytes, Some(&context))
        .map_err(|error| PatcherError::format(format!("{path}: {error}")))
}

fn shared_names(archive: &Archive, dictionary: Option<&[u8]>) -> Result<Vec<BlkText>> {
    match archive.files.get(NAME_MAP_PATH) {
        Some(bytes) => Ok(parse_shared_name_map(bytes, dictionary)?.names),
        None => Ok(Vec::new()),
    }
}

/// The pack's zstd dictionary, if it has one.
fn find_dictionary(archive: &Archive) -> Result<Option<Vec<u8>>> {
    let mut found = archive
        .files
        .iter()
        .filter(|(path, _)| path.ends_with(".dict"));
    let first = found.next().map(|(_, content)| content.clone());
    if let Some((path, _)) = found.next() {
        return Err(PatcherError::edit(format!(
            "the data pack has several zstd dictionaries, including {path}"
        )));
    }
    Ok(first)
}
