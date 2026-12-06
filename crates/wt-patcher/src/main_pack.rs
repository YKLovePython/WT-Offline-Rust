//! Rebuild aces.vromfs.bin with the engine settings' server addresses pointed at the local
//! server.
//!
//! config/settings.blk, block `network`: publicConfigsUrl and publicConfigsUrls are where the
//! engine's public-configs module downloads files at startup, including a signed network.blk
//! that would replace the one in char.vromfs.bin. On a machine with internet access that
//! download would succeed and point the game back at Gaijin's servers. Redirected, the request
//! reaches the local server; it has no such file, so the game keeps the network.blk of
//! char.vromfs.bin.
//!
//! Only the `network` block is touched: the rest of settings.blk is engine configuration, not
//! server addresses.

use wt_blk::{find_block_mut, BlkBlock};

use crate::address::{redirect_addresses, AddressChange};
use crate::endpoint::LocalEndpoint;
use crate::error::{PatcherError, Result};
use crate::pack_edit::{edit_pack_blks, BlkEdit};

pub const ENGINE_SETTINGS_PATH: &str = "config/settings.blk";
const NETWORK_BLOCK: &str = "network";

#[derive(Debug, Clone, Default)]
pub struct MainPackResult {
    pub pack: Vec<u8>,
    pub addresses: Vec<AddressChange>,
}

pub fn rebuild_main_pack(stock_pack: &[u8], endpoint: &LocalEndpoint) -> Result<MainPackResult> {
    let mut addresses = Vec::new();
    let pack = {
        let mut edit = |root: &mut BlkBlock| -> Result<()> {
            let network = find_block_mut(root, NETWORK_BLOCK).ok_or_else(|| {
                PatcherError::edit(format!(
                    "{ENGINE_SETTINGS_PATH} has no \"{NETWORK_BLOCK}\" block; this game build differs from the verified ones"
                ))
            })?;
            addresses = redirect_addresses(network, endpoint, &[NETWORK_BLOCK]);
            Ok(())
        };
        let mut edits = [BlkEdit {
            path: ENGINE_SETTINGS_PATH,
            edit: &mut edit,
        }];
        edit_pack_blks(stock_pack, &mut edits, &[])?
    };
    Ok(MainPackResult { pack, addresses })
}
