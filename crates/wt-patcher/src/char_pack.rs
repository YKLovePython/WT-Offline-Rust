//! Rebuild char.vromfs.bin: `config/network.blk` pointed at the local server, the offline
//! version's features turned on in `config/game_settings.blk`, every vehicle shown in the tech
//! tree (`config/shop.blk`) and, when the game copy has no decal source from the player,
//! placeholder decal and skin indexes.

use wt_blk::BlkBlock;
use wt_vromfs::read_archive;

use crate::decals::{offline_decal_index, DECALS_CONFIG_PATH, DECALS_INDEX_PATH};
use crate::endpoint::LocalEndpoint;
use crate::error::{PatcherError, Result};
use crate::features::{enable_features_for_everyone, GAME_SETTINGS_PATH, OFFLINE_FEATURES};
use crate::network::{redirect_network_config, NetworkRedirectReport, NETWORK_CONFIG_PATH};
use crate::pack_edit::{edit_pack_blks, read_pack_blk, AddedFile, BlkEdit};
use crate::shop::{reveal_hidden_vehicles, SHOP_PATH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharPackOptions {
    /// Store the placeholder decal index (false when the player's own web cache is copied).
    pub placeholder_decals: bool,
    pub local_registration: bool,
}

impl Default for CharPackOptions {
    fn default() -> Self {
        Self {
            placeholder_decals: true,
            local_registration: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CharPackResult {
    pub pack: Vec<u8>,
    pub network: NetworkRedirectReport,
    /// Features that are now on for every player.
    pub features: Vec<String>,
    /// Vehicles that were hidden from players who had not researched or bought them.
    pub revealed_vehicles: usize,
    /// Decals in the placeholder index; `None` when the index was left out.
    pub placeholder_decals: Option<usize>,
}

pub fn rebuild_char_pack(
    stock_pack: &[u8],
    endpoint: &LocalEndpoint,
    options: CharPackOptions,
) -> Result<CharPackResult> {
    let decals = if options.placeholder_decals {
        if read_archive(stock_pack)?
            .files
            .contains_key(DECALS_INDEX_PATH)
        {
            return Err(PatcherError::edit(format!(
                "the data pack already has {DECALS_INDEX_PATH}; this folder looks like an offline copy, \
                 so use the stock game folder as the input"
            )));
        }
        Some(offline_decal_index(&read_pack_blk(
            stock_pack,
            DECALS_CONFIG_PATH,
        )?)?)
    } else {
        None
    };
    let added: &[AddedFile] = decals.as_ref().map_or(&[], |index| index.files.as_slice());

    let mut network = None;
    let mut features = Vec::new();
    let mut revealed_vehicles = 0;
    let pack = {
        let mut network_edit = |root: &mut BlkBlock| -> Result<()> {
            network = Some(redirect_network_config(
                root,
                endpoint,
                options.local_registration,
            ));
            Ok(())
        };
        let mut features_edit = |root: &mut BlkBlock| -> Result<()> {
            features = enable_features_for_everyone(root, OFFLINE_FEATURES);
            Ok(())
        };
        let mut shop_edit = |root: &mut BlkBlock| -> Result<()> {
            revealed_vehicles = reveal_hidden_vehicles(root);
            Ok(())
        };
        let mut edits = [
            BlkEdit {
                path: NETWORK_CONFIG_PATH,
                edit: &mut network_edit,
            },
            BlkEdit {
                path: GAME_SETTINGS_PATH,
                edit: &mut features_edit,
            },
            BlkEdit {
                path: SHOP_PATH,
                edit: &mut shop_edit,
            },
        ];
        edit_pack_blks(stock_pack, &mut edits, added)?
    };

    Ok(CharPackResult {
        pack,
        network: network.expect("the network edit ran"),
        features,
        revealed_vehicles,
        placeholder_decals: decals.map(|index| index.decals),
    })
}
