//! Rebuild aces.vromfs.bin with the engine settings' server addresses pointed at the local
//! server, and the offline store bundles registered in `config/gui.blk`.
//!
//! config/settings.blk, block `network`: publicConfigsUrl and publicConfigsUrls are where the
//! engine's public-configs module downloads files at startup, including a signed network.blk
//! that would replace the one in char.vromfs.bin. On a machine with internet access that
//! download would succeed and point the game back at Gaijin's servers. Redirected, the request
//! reaches the local server; it has no such file, so the game keeps the network.blk of
//! char.vromfs.bin.
//!
//! Only the `network` block of settings.blk is touched: the rest is engine configuration, not
//! server addresses.

use wt_blk::{ensure_block, find_block_mut, set_param, BlkBlock, BlkValue};

use crate::address::{redirect_addresses, AddressChange};
use crate::endpoint::LocalEndpoint;
use crate::error::{PatcherError, Result};
use crate::pack_edit::{edit_pack_blks, BlkEdit};

pub const ENGINE_SETTINGS_PATH: &str = "config/settings.blk";
pub const GUI_CONFIG_PATH: &str = "config/gui.blk";
const NETWORK_BLOCK: &str = "network";

/// GUIDs added to `config/gui.blk` `bundles/guid` so `scripts/onlineShop/entitlementsInfo.nut`
/// requests GJN prices for GJN-priced Premium Account tiers alongside the stock eagles* packs.
pub const EXTRA_STORE_BUNDLE_GUIDS: &[(&str, &str)] = &[
    ("wto_prem_20d", "A1E00020-5754-4F46-8F00-000000000020"),
    ("wto_prem_60d", "A1E00060-5754-4F46-8F00-000000000060"),
    ("wto_prem_180d", "A1E00180-5754-4F46-8F00-000000000180"),
];

#[derive(Debug, Clone, Default)]
pub struct MainPackResult {
    pub pack: Vec<u8>,
    pub addresses: Vec<AddressChange>,
    /// Store bundle GUIDs now present in `config/gui.blk` (premium tiers plus extras).
    pub bundle_guids: usize,
}

/// `extra_bundles` holds `(entitlement, guid)` for gift vehicles and multi-vehicle packs, as
/// `crate::bundles::offline_pack_bundle_guids` builds them.
pub fn rebuild_main_pack(
    stock_pack: &[u8],
    endpoint: &LocalEndpoint,
    extra_bundles: &[(String, String)],
) -> Result<MainPackResult> {
    let mut addresses = Vec::new();
    let mut bundles: Vec<(&str, &str)> = EXTRA_STORE_BUNDLE_GUIDS.to_vec();
    bundles.extend(
        extra_bundles
            .iter()
            .map(|(entitlement, guid)| (entitlement.as_str(), guid.as_str())),
    );
    let bundle_guids = bundles.len();

    let pack = {
        let mut settings_edit = |root: &mut BlkBlock| -> Result<()> {
            let network = find_block_mut(root, NETWORK_BLOCK).ok_or_else(|| {
                PatcherError::edit(format!(
                    "{ENGINE_SETTINGS_PATH} has no \"{NETWORK_BLOCK}\" block; this game build differs from the verified ones"
                ))
            })?;
            addresses = redirect_addresses(network, endpoint, &[NETWORK_BLOCK]);
            Ok(())
        };
        let mut gui_edit = |root: &mut BlkBlock| -> Result<()> {
            let guid_block = ensure_block(ensure_block(root, "bundles"), "guid");
            for (entitlement, guid) in &bundles {
                set_param(guid_block, *entitlement, BlkValue::String((*guid).into()));
            }
            Ok(())
        };
        let mut edits = [
            BlkEdit {
                path: ENGINE_SETTINGS_PATH,
                edit: &mut settings_edit,
            },
            BlkEdit {
                path: GUI_CONFIG_PATH,
                edit: &mut gui_edit,
            },
        ];
        edit_pack_blks(stock_pack, &mut edits, &[])?
    };
    Ok(MainPackResult {
        pack,
        addresses,
        bundle_guids,
    })
}
