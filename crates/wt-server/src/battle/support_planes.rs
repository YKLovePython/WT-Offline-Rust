//! Mission support planes and the equipment records unowned support units need.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-support-planes.ts` and
//! `modifications/support-plane-modifications.ts` (AGPL-3.0-or-later).

use std::collections::HashSet;

use wt_blk::{find_block, BlkBlock, BlkValue};

use crate::datasets::BattleSpawnRulesData;
use crate::modifications::EquipmentCatalogue;
use crate::profile_rules::record_name;

pub fn support_plane_units(rules: &BattleSpawnRulesData) -> HashSet<String> {
    let mut units = HashSet::new();
    for presets in rules.support_planes.values() {
        for preset in presets {
            for unit in preset.units.values() {
                units.insert(unit.unit_name.clone());
            }
        }
    }
    units
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportPlaneModification {
    pub vehicle: String,
    pub modification: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportPlaneWeapon {
    pub vehicle: String,
    pub weapon: String,
    pub count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SupportUnitEquipmentGrants {
    pub modifications: Vec<SupportPlaneModification>,
    pub weapons: Vec<SupportPlaneWeapon>,
}

pub fn support_plane_modifications(
    rules: &BattleSpawnRulesData,
    catalogue: &EquipmentCatalogue,
) -> SupportUnitEquipmentGrants {
    let mut seen_mods: HashSet<String> = HashSet::new();
    let mut seen_weapons: HashSet<String> = HashSet::new();
    let mut modifications = Vec::new();
    let mut weapons = Vec::new();
    let mut add_mod = |vehicle: &str, modification: &str| {
        let key = format!("{vehicle}/{modification}");
        if seen_mods.insert(key) {
            modifications.push(SupportPlaneModification {
                vehicle: vehicle.to_string(),
                modification: modification.to_string(),
            });
        }
    };
    let mut add_weapon = |vehicle: &str, weapon: &str, count: i64| {
        let key = format!("{vehicle}/{weapon}");
        if seen_weapons.insert(key) {
            weapons.push(SupportPlaneWeapon {
                vehicle: vehicle.to_string(),
                weapon: weapon.to_string(),
                count: count.max(1),
            });
        }
    };
    for presets in rules.support_planes.values() {
        for preset in presets {
            for unit in preset.units.values() {
                let facts = catalogue.weapon(&unit.unit_name, &unit.weapon);
                add_weapon(
                    &unit.unit_name,
                    &unit.weapon,
                    facts.map(|facts| facts.max_count).unwrap_or(1),
                );
                if let Some(facts) = facts {
                    for modification in &facts.requires {
                        add_mod(&unit.unit_name, modification);
                    }
                    for container in &facts.sum_weapons {
                        let container_facts = catalogue.weapon(&unit.unit_name, container);
                        add_weapon(
                            &unit.unit_name,
                            container,
                            container_facts.map(|facts| facts.max_count).unwrap_or(1),
                        );
                        if let Some(container_facts) = container_facts {
                            for modification in &container_facts.requires {
                                add_mod(&unit.unit_name, modification);
                            }
                        }
                    }
                }
            }
        }
    }
    for ucav in &rules.strike_ucavs {
        let Some(vehicle) = catalogue.vehicle(&ucav.unit_name) else {
            continue;
        };
        for weapon in &vehicle.weapons {
            add_weapon(&ucav.unit_name, &weapon.name, weapon.max_count);
            for modification in &weapon.requires {
                add_mod(&ucav.unit_name, modification);
            }
        }
    }
    SupportUnitEquipmentGrants {
        modifications,
        weapons,
    }
}

pub fn grant_support_plane_modifications(
    profile: &mut BlkBlock,
    grants: &SupportUnitEquipmentGrants,
) {
    if !grants.modifications.is_empty() {
        let existing: HashSet<String> = find_block(profile, "modifications")
            .map(|block| {
                block
                    .blocks
                    .iter()
                    .map(|entry| entry.name.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        let mut existing = existing;
        for grant in &grants.modifications {
            let key = record_name(&grant.vehicle, &grant.modification);
            if !existing.insert(key.clone()) {
                continue;
            }
            let mods_block = wt_blk::ensure_block(profile, "modifications");
            let mut entry = BlkBlock::new(key.as_str());
            entry
                .params
                .push(wt_blk::BlkParam::new("count", BlkValue::Int64(1)));
            mods_block.blocks.push(entry);
        }
    }
    if !grants.weapons.is_empty() {
        let mut existing: HashSet<String> = find_block(profile, "weapons")
            .map(|block| {
                block
                    .blocks
                    .iter()
                    .map(|entry| entry.name.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        for grant in &grants.weapons {
            let key = format!("{}_{}", grant.vehicle, grant.weapon);
            if !existing.insert(key.clone()) {
                continue;
            }
            let weapons_block = wt_blk::ensure_block(profile, "weapons");
            let mut entry = BlkBlock::new(key.as_str());
            entry
                .params
                .push(wt_blk::BlkParam::new("count", BlkValue::Int64(grant.count)));
            weapons_block.blocks.push(entry);
        }
    }
}
