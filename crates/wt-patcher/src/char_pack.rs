//! Rebuild char.vromfs.bin with config/network.blk pointed at the local server.
//!
//! Later phases add the offline features (`config/game_settings.blk`), the tech tree
//! (`config/shop.blk`) and placeholder decals; the pack editing API is shared with them.

use wt_blk::BlkBlock;

use crate::error::Result;
use crate::network::{redirect_network_config, NetworkRedirectReport, NETWORK_CONFIG_PATH};
use crate::pack_edit::{edit_pack_blks, BlkEdit};

#[derive(Debug, Clone, Default)]
pub struct CharPackResult {
    pub pack: Vec<u8>,
    pub network: NetworkRedirectReport,
}

pub fn rebuild_char_pack(
    stock_pack: &[u8],
    endpoint: &crate::endpoint::LocalEndpoint,
    local_registration: bool,
) -> Result<CharPackResult> {
    let mut network = None;
    let pack = {
        let mut edit = |root: &mut BlkBlock| -> Result<()> {
            network = Some(redirect_network_config(root, endpoint, local_registration));
            Ok(())
        };
        let mut edits = [BlkEdit {
            path: NETWORK_CONFIG_PATH,
            edit: &mut edit,
        }];
        edit_pack_blks(stock_pack, &mut edits, &[])?
    };
    Ok(CharPackResult {
        pack,
        network: network.expect("the edit ran"),
    })
}
