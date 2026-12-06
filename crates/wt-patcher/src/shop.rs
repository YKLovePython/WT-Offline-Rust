//! Show the tech-tree vehicles the live game hides until they are researched or on sale.
//!
//! `char.vromfs.bin` `config/shop.blk`: country -> branch -> column -> vehicle (grouped vehicles
//! one level deeper). The stock UI hides a vehicle when its entry has
//!
//! - `showOnlyWhenResearch:b` until the player researches it,
//! - `showOnlyWhenAvailableForPurchase:b` except while a promotion sells it.
//!
//! Both flags are removed. `showOnlyWhenBought:b` stays: it marks event and promotion prizes,
//! mission copies of tree vehicles, drones, floatplanes that come with ships, and launchers of
//! split air-defence systems, which are not part of the tree for anyone who was not given them.

use wt_blk::BlkBlock;

pub const SHOP_PATH: &str = "config/shop.blk";

const HIDING_FLAGS: &[&str] = &["showOnlyWhenResearch", "showOnlyWhenAvailableForPurchase"];

/// Remove the hiding flags in place; returns how many vehicle entries were hidden before.
pub fn reveal_hidden_vehicles(shop: &mut BlkBlock) -> usize {
    let mut revealed = 0;
    for country in &mut shop.blocks {
        reveal_in(country, &mut revealed);
    }
    revealed
}

fn reveal_in(block: &mut BlkBlock, revealed: &mut usize) {
    for entry in &mut block.blocks {
        let before = entry.params.len();
        entry
            .params
            .retain(|param| !HIDING_FLAGS.iter().any(|flag| param.name == *flag));
        if entry.params.len() != before {
            *revealed += 1;
        }
        reveal_in(entry, revealed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::{BlkParam, BlkValue};

    #[test]
    fn removes_only_the_two_hiding_flags() {
        let mut shop = BlkBlock::new("");
        let mut country = BlkBlock::new("germany");
        let mut branch = BlkBlock::new("army");
        let mut vehicle = BlkBlock::new("germ_panther_2");
        vehicle
            .params
            .push(BlkParam::new("showOnlyWhenResearch", BlkValue::Bool(true)));
        vehicle.params.push(BlkParam::new(
            "showOnlyWhenAvailableForPurchase",
            BlkValue::Bool(true),
        ));
        vehicle
            .params
            .push(BlkParam::new("showOnlyWhenBought", BlkValue::Bool(true)));
        vehicle.params.push(BlkParam::new("rank", BlkValue::Int(5)));
        let mut group = BlkBlock::new("group");
        group
            .params
            .push(BlkParam::new("showOnlyWhenResearch", BlkValue::Bool(true)));
        branch.blocks.push(vehicle);
        branch.blocks.push(group);
        country.blocks.push(branch);
        shop.blocks.push(country);

        assert_eq!(reveal_hidden_vehicles(&mut shop), 2);
        let vehicle = &shop.blocks[0].blocks[0].blocks[0];
        assert_eq!(vehicle.params.len(), 2);
        assert!(vehicle
            .params
            .iter()
            .all(|param| param.name != "showOnlyWhenResearch"
                && param.name != "showOnlyWhenAvailableForPurchase"));
        assert!(shop.blocks[0].blocks[0].blocks[1].params.is_empty());
        assert_eq!(reveal_hidden_vehicles(&mut shop), 0);
    }
}
