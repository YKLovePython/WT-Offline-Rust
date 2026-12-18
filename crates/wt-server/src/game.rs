//! The player's game files, opened read-only.
//!
//! Every static fact the local server needs (the new-account template, vehicle prices, the
//! tech tree) is read out of the data packs the player already owns; nothing is shipped with
//! this repository. Packs are small (the char pack is about 1 MB) and are kept open once read.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use wt_blk::{decode_blk, parse_shared_name_map, BlkBlock, BlkText, SharedNameContext};
use wt_vromfs::{get_file, read_archive, Archive, NAME_MAP_PATH};

use crate::error::{Result, ServerError};

/// File names inside the game folder.
pub const CHAR_PACK: &str = "char.vromfs.bin";
pub const MIS_PACK: &str = "mis.vromfs.bin";
pub const ACES_PACK: &str = "aces.vromfs.bin";

/// File names inside the char pack.
pub const NEW_ACCOUNT_TEMPLATE: &str = "config/default_user.blk";
pub const VEHICLE_ECONOMY: &str = "config/wpcost.blk";
pub const SHOP: &str = "config/shop.blk";

/// One data pack, with its shared name map and zstd dictionary.
pub struct GamePack {
    archive: Archive,
    names: Vec<BlkText>,
    dictionary: Option<Vec<u8>>,
}

impl GamePack {
    pub fn open(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).map_err(|error| {
            ServerError::Message(format!("reading the data pack {}: {error}", path.display()))
        })?;
        let archive = read_archive(&bytes).map_err(|error| {
            ServerError::Message(format!("the data pack {}: {error}", path.display()))
        })?;
        let dictionary = find_dictionary(&archive)?;
        let names = match archive.files.get(NAME_MAP_PATH) {
            Some(map) => {
                parse_shared_name_map(map, dictionary.as_deref())
                    .map_err(|error| {
                        ServerError::Message(format!(
                            "the shared name map of {}: {error}",
                            path.display()
                        ))
                    })?
                    .names
            }
            None => Vec::new(),
        };
        Ok(Self {
            archive,
            names,
            dictionary,
        })
    }

    pub fn read_bytes(&self, path: &str) -> Result<&[u8]> {
        get_file(&self.archive, path)
            .map_err(|error| ServerError::Message(format!("the data pack: {error}")))
    }

    /// Every file path in the pack.
    pub fn paths(&self) -> Vec<String> {
        self.archive.files.keys().cloned().collect()
    }

    pub fn has_file(&self, path: &str) -> bool {
        self.archive.files.contains_key(path)
    }

    /// A BLK document of the pack, with the pack's shared names and dictionary.
    pub fn read_blk(&self, path: &str) -> Result<BlkBlock> {
        let bytes = self.read_bytes(path)?;
        let context = SharedNameContext {
            names: &self.names,
            dictionary: self.dictionary.as_deref(),
        };
        decode_blk(bytes, Some(&context))
            .map_err(|error| ServerError::Message(format!("the data pack file {path}: {error}")))
    }
}

fn find_dictionary(archive: &Archive) -> Result<Option<Vec<u8>>> {
    let mut found = archive
        .files
        .iter()
        .filter(|(path, _)| path.ends_with(".dict"));
    let first = found.next().map(|(_, content)| content.clone());
    if let Some((path, _)) = found.next() {
        return Err(ServerError::Message(format!(
            "the data pack has several zstd dictionaries, including {path}"
        )));
    }
    Ok(first)
}

/// The player's game folder, opened lazily.
pub struct GameFiles {
    folder: Option<PathBuf>,
    packs: Mutex<HashMap<&'static str, Arc<GamePack>>>,
}

impl GameFiles {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            packs: Mutex::new(HashMap::new()),
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn pack(&self, name: &'static str) -> Result<Arc<GamePack>> {
        let Some(folder) = &self.folder else {
            return Err(ServerError::Message(format!(
                "no game folder; start the server with --game pointing at War Thunder to read {name}"
            )));
        };
        let mut packs = self
            .packs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(pack) = packs.get(name) {
            return Ok(pack.clone());
        }
        let pack = Arc::new(GamePack::open(&folder.join(name))?);
        packs.insert(name, pack.clone());
        Ok(pack)
    }

    /// Gaijin's new-account profile template.
    pub fn new_account_template(&self) -> Result<BlkBlock> {
        self.pack(CHAR_PACK)?.read_blk(NEW_ACCOUNT_TEMPLATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_game_folder_explains_the_flag() {
        let files = GameFiles::new(None);
        let error = match files.pack(CHAR_PACK) {
            Ok(_) => panic!("a missing game folder must fail"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("--game"), "{error}");
    }

    #[test]
    fn the_real_char_pack_reads_when_the_test_data_is_there() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let files = GameFiles::new(Some(PathBuf::from(folder)));
        let template = files.new_account_template().unwrap();
        assert!(!template.blocks.is_empty() || !template.params.is_empty());
    }
}
