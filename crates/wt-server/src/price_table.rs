//! The price table the char server sends for `cln_get_price_ex`.
//!
//! Everything the client looks up lives under the top-level block `Common`, because that is
//! where the client's price lookup falls back when no language block matches. Every entry is
//! read as `cost:i` (silver lions), `costGold:i` (golden eagles) and `openCostGold:i`; zero
//! prices are left out.
//!
//! Ported from WT-Offline `apps/server/src/char/actions/price-table.ts`
//! (AGPL-3.0-or-later).

use wt_blk::{BlkBlock, BlkParam, BlkValue};

use crate::datasets::REPAIR_MODES;
use crate::game_data::GameData;

pub fn build_price_table(data: &GameData) -> BlkBlock {
    let mut common = BlkBlock::new("Common");
    common.blocks.push(vehicle_section(data));
    common.blocks.extend(decor_sections(data));
    common.blocks.push(skill_pack_section(data));
    common.blocks.push(unlock_section(data));
    common.blocks.push(item_section(data));
    let mut trophy_prices = BlkBlock::new("trophy");
    let _ = &mut trophy_prices;

    let mut root = BlkBlock::new("");
    root.blocks.push(common);
    root
}

fn int_param(name: &str, value: i64) -> BlkParam {
    BlkParam::new(name, BlkValue::Int(value as i32))
}

fn price_params(silver_lions: i64, golden_eagles: i64) -> Vec<BlkParam> {
    let mut params = Vec::new();
    if silver_lions != 0 {
        params.push(int_param("cost", silver_lions));
    }
    if golden_eagles != 0 {
        params.push(int_param("costGold", golden_eagles));
    }
    params
}

fn block_with_params(name: &str, params: Vec<BlkParam>) -> BlkBlock {
    let mut block = BlkBlock::new(name);
    block.params = params;
    block
}

fn vehicle_section(data: &GameData) -> BlkBlock {
    let mut vehicles = Vec::new();
    for vehicle in data.tech_tree.all() {
        let mut blocks = Vec::new();
        if let Some(fitted) = data.equipment.vehicle(&vehicle.name) {
            let mods: Vec<BlkBlock> = fitted
                .modifications
                .iter()
                .filter(|modification| {
                    modification.silver_lions > 0
                        || modification.golden_eagles > 0
                        || modification.open_golden_eagles > 0
                })
                .map(|modification| {
                    let mut params =
                        price_params(modification.silver_lions, modification.golden_eagles);
                    if modification.open_golden_eagles > 0 {
                        params.push(int_param("openCostGold", modification.open_golden_eagles));
                    }
                    block_with_params(&modification.name, params)
                })
                .collect();
            let weapons: Vec<BlkBlock> = fitted
                .weapons
                .iter()
                .filter(|weapon| weapon.silver_lions > 0 || weapon.golden_eagles > 0)
                .map(|weapon| {
                    block_with_params(
                        &weapon.name,
                        price_params(weapon.silver_lions, weapon.golden_eagles),
                    )
                })
                .collect();
            if !mods.is_empty() {
                let mut block = BlkBlock::new("mods");
                block.blocks = mods;
                blocks.push(block);
            }
            if !weapons.is_empty() {
                let mut block = BlkBlock::new("weapons");
                block.blocks = weapons;
                blocks.push(block);
            }
            if let Some(spare) = &fitted.spare {
                blocks.push(block_with_params(
                    "spare",
                    price_params(spare.silver_lions, spare.golden_eagles),
                ));
            }
        }
        if let Some(repair) = data.repair.vehicle(&vehicle.name) {
            let modes: Vec<BlkBlock> = REPAIR_MODES
                .iter()
                .filter(|mode| repair.cost.get(mode) > 0.0)
                .map(|mode| {
                    block_with_params(
                        &mode.to_lowercase(),
                        price_params(repair.cost.get(mode) as i64, 0),
                    )
                })
                .collect();
            if !modes.is_empty() {
                let mut block = BlkBlock::new("repair");
                block.blocks = modes;
                blocks.push(block);
            }
        }
        if let Some(training) = data.crew_skills.training(&vehicle.name) {
            if training.expert > 0 || training.ace_golden_eagles > 0 {
                let mut spec_blocks = Vec::new();
                if training.expert > 0 {
                    spec_blocks.push(block_with_params(
                        "spec_expert",
                        price_params(training.expert, 0),
                    ));
                }
                if training.ace_golden_eagles > 0 {
                    spec_blocks.push(block_with_params(
                        "spec_ace",
                        price_params(0, training.ace_golden_eagles),
                    ));
                }
                let mut block = BlkBlock::new("specialization");
                block.blocks = spec_blocks;
                blocks.push(block);
            }
        }
        if !blocks.is_empty() || vehicle.silver_lions > 0 || vehicle.golden_eagles > 0 {
            let mut entry = block_with_params(
                &vehicle.name,
                price_params(vehicle.silver_lions, vehicle.golden_eagles),
            );
            entry.blocks = blocks;
            vehicles.push(entry);
        }
    }
    let mut section = BlkBlock::new("aircrafts");
    section.blocks = vehicles;
    section
}

fn decor_sections(data: &GameData) -> Vec<BlkBlock> {
    const ORDER: [(crate::decor::DecorKind, &str); 3] = [
        (crate::decor::DecorKind::Skin, "skins"),
        (crate::decor::DecorKind::Decal, "decals"),
        (crate::decor::DecorKind::Attachable, "attachable"),
    ];
    let mut sections = Vec::new();
    for (kind, name) in ORDER {
        let entries: Vec<BlkBlock> = data
            .decor
            .all()
            .into_iter()
            .filter(|price| price.kind == kind)
            .map(|price| {
                block_with_params(
                    &price.key,
                    price_params(price.silver_lions, price.golden_eagles),
                )
            })
            .collect();
        if !entries.is_empty() {
            let mut section = BlkBlock::new(name);
            section.blocks = entries;
            sections.push(section);
        }
    }
    sections
}

fn skill_pack_section(data: &GameData) -> BlkBlock {
    let mut section = BlkBlock::new("skills");
    section.blocks = data
        .crew_skills
        .packs()
        .map(|pack| block_with_params(&pack.name, price_params(0, pack.golden_eagles)))
        .collect();
    section
}

fn unlock_section(data: &GameData) -> BlkBlock {
    let mut section = BlkBlock::new("unlocks");
    section.blocks = data
        .unlocks
        .all()
        .into_iter()
        .map(|price| {
            block_with_params(
                &price.id,
                price_params(price.silver_lions, price.golden_eagles),
            )
        })
        .collect();
    section
}

fn item_section(data: &GameData) -> BlkBlock {
    let mut section = BlkBlock::new("items");
    section.blocks = data
        .items
        .for_sale()
        .into_iter()
        .map(|item| {
            block_with_params(
                &item.name,
                price_params(item.silver_lions, item.golden_eagles),
            )
        })
        .collect();
    section
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameFiles;
    use crate::profile::int_field;

    #[test]
    fn the_real_pack_produces_a_common_section_with_prices() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let game = GameFiles::new(Some(folder.into()));
        let data = GameData::load(&game).unwrap();
        let table = build_price_table(&data);
        let common = wt_blk::find_block(&table, "Common").unwrap();
        let aircrafts = wt_blk::find_block(common, "aircrafts").unwrap();
        assert!(aircrafts.blocks.len() > 100);
        let p26 = wt_blk::find_block(aircrafts, "p-26a_34_m2").unwrap();
        assert!(
            int_field(p26, "cost").unwrap_or(0) > 0
                || int_field(p26, "costGold").unwrap_or(0) > 0
                || !p26.blocks.is_empty()
        );
        assert!(!wt_blk::find_block(common, "skills")
            .unwrap()
            .blocks
            .is_empty());
        assert!(!wt_blk::find_block(common, "unlocks")
            .unwrap()
            .blocks
            .is_empty());
        assert!(!wt_blk::find_block(common, "items")
            .unwrap()
            .blocks
            .is_empty());
        let skins = wt_blk::find_block(common, "skins").unwrap();
        assert!(!skins.blocks.is_empty());
        assert!(
            int_field(&skins.blocks[0], "cost").unwrap_or(0) > 0
                || int_field(&skins.blocks[0], "costGold").unwrap_or(0) > 0
        );
    }
}
