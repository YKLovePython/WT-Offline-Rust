//! Offline store bundle GUIDs for `config/gui.blk` `bundles/guid`.
//!
//! The game opens a gift vehicle's own store page only when `getBundleId(<entitlement>)` finds
//! a GUID for it; the URL then comes from the local server's `item_info.php` `url` field. Every
//! vehicle carrying `gift` in `char.vromfs.bin` `config/wpcost.blk` gets
//! `stable_guid(wto_pack_<vehicle>)`, and every multi-vehicle pack the local server sells gets
//! `stable_guid(<pack id>)`. Entries the store does not sell are never looked up, so
//! registering extra ones is harmless.

use std::collections::BTreeSet;

use wt_blk::{single_vehicle_pack_id, stable_guid, BlkBlock};

pub const WPCOST_PATH: &str = "config/wpcost.blk";

/// Vehicles that carry `gift` in `config/wpcost.blk`.
pub fn gift_vehicles(wpcost: &BlkBlock) -> Vec<String> {
    wpcost
        .blocks
        .iter()
        .filter(|unit| unit.params.iter().any(|param| param.name == "gift"))
        .map(|unit| unit.name.to_string_lossy().into_owned())
        .collect()
}

/// `(entitlement, guid)` for every gift vehicle and every extra pack id, sorted by entitlement.
pub fn offline_pack_bundle_guids(
    wpcost: &BlkBlock,
    multi_vehicle_pack_ids: &[&str],
) -> Vec<(String, String)> {
    let mut ids: BTreeSet<String> = multi_vehicle_pack_ids
        .iter()
        .map(|id| (*id).to_string())
        .collect();
    for vehicle in gift_vehicles(wpcost) {
        ids.insert(single_vehicle_pack_id(&vehicle));
    }
    ids.into_iter()
        .map(|id| {
            let guid = stable_guid(&id);
            (id, guid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::{BlkParam, BlkValue};

    #[test]
    fn registers_gift_vehicles_and_extra_packs() {
        let mut wpcost = BlkBlock::new("");
        let mut gift = BlkBlock::new("us_m4a2");
        gift.params
            .push(BlkParam::new("gift", BlkValue::Bool(true)));
        let mut plain = BlkBlock::new("us_m4");
        plain.params.push(BlkParam::new("cost", BlkValue::Int(1)));
        wpcost.blocks.push(gift);
        wpcost.blocks.push(plain);

        let bundles = offline_pack_bundle_guids(&wpcost, &["wto_pack_bundle"]);
        assert_eq!(bundles.len(), 2);
        let ids: Vec<&str> = bundles.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["wto_pack_bundle", "wto_pack_us_m4a2"]);
        for (id, guid) in &bundles {
            assert_eq!(guid, &stable_guid(id));
            assert_eq!(guid.len(), 36);
        }
    }
}
