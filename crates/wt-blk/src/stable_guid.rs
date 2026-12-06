//! Deterministic GUID derived from a text (SHA-1, formatted 8-4-4-4-12, upper case).
//!
//! The build registers `stable_guid(<entitlement>)` for the offline vehicle packs in
//! `config/gui.blk` `bundles/guid`, and the local server gives the same GUID to the same
//! store product, so the game's `getBundleId` -> `get_url_for_purchase` -> `item_info.php`
//! chain finds the pack.

use sha1::{Digest, Sha1};

pub fn stable_guid(text: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("wto-bundle:{text}"));
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02X}");
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Entitlement name of a single-vehicle offline pack (store-catalogue and the build agree on it).
pub fn single_vehicle_pack_id(vehicle: &str) -> String {
    format!("wto_pack_{vehicle}")
}
