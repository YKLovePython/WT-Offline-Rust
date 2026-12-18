//! Extra vehicles a battle adds to the player's lineup (support plane, strike UCAV, random
//! spawn groups).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-extra-slots.ts` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use crate::battle::random_below;
use crate::battle::ranks::vehicle_mrank;
use crate::datasets::{
    BattleSpawnRulesData, CatalogueVehicle, RandomSpawnGroup, RandomSpawnUnit, SupportPlanePreset,
};
use crate::game_modes::GameModeDeclaration;

/// The LocalMP host tracks crew slots in a 32-bit mask.
pub const MAX_BATTLE_CREW_SLOTS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraBattleSlot {
    pub unit_name: String,
    /// Fixed spawn cost (`mission customSpawnScore.persistent_costs`); absent = stock formula.
    pub persistent_cost: Option<i32>,
    /// Every modification of the unit is enabled.
    pub all_modifications: bool,
    /// The modifications enabled when not `all_modifications`.
    pub modifications: Vec<String>,
    pub force_weapon: Option<String>,
    /// The RandomSpawnUnits group the vehicle was drawn from.
    pub group_name: Option<String>,
}

pub struct ExtraBattleSlotsInput<'a> {
    pub country: &'a str,
    pub slot_vehicles: &'a [String],
    pub declaration: &'a GameModeDeclaration,
    pub player_mrank: i32,
    pub session_max_mrank: i32,
    pub vehicles_by_name: &'a HashMap<String, CatalogueVehicle>,
    pub rules: &'a BattleSpawnRulesData,
    pub strike_ucav_modes: &'a [String],
    pub strike_ucav_session_mrank_allowance: i32,
    pub strike_ucav_spawn_score: i32,
}

pub fn select_extra_battle_slots(input: &ExtraBattleSlotsInput<'_>) -> Vec<ExtraBattleSlot> {
    let room = MAX_BATTLE_CREW_SLOTS.saturating_sub(input.slot_vehicles.len());
    if input.declaration.multi_slot == Some(false) || room == 0 {
        return Vec::new();
    }
    let mut support_slots = Vec::new();
    if let Some(support_plane) = support_plane_slot(input) {
        support_slots.push(support_plane);
    }
    if let Some(ucav) = strike_ucav_slot(input) {
        support_slots.push(ucav);
    }
    let mut slots = Vec::new();
    let groups = input
        .rules
        .random_spawn_units
        .get(input.declaration.economic_name)
        .and_then(|by_country| by_country.get(input.country))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for group in groups {
        if slots.len() + support_slots.len() >= room {
            break;
        }
        let options = random_group_options(group, input);
        if options.is_empty() {
            continue;
        }
        let chosen = options[random_below(options.len())].clone();
        slots.push(ExtraBattleSlot {
            unit_name: chosen.unit_name,
            persistent_cost: None,
            all_modifications: false,
            modifications: chosen.add_modifications,
            force_weapon: chosen.force_weapon,
            group_name: Some(group.name.clone()),
        });
    }
    let mut result = slots;
    result.extend(support_slots);
    result.truncate(room);
    result
}

fn support_plane_slot(input: &ExtraBattleSlotsInput<'_>) -> Option<ExtraBattleSlot> {
    let presets: &[SupportPlanePreset] = input
        .rules
        .support_planes
        .get(input.declaration.name)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let preset = presets.iter().find(|preset| {
        input.session_max_mrank >= preset.min_mrank && input.session_max_mrank <= preset.max_mrank
    })?;
    let unit = preset.units.get(input.country)?;
    Some(ExtraBattleSlot {
        unit_name: unit.unit_name.clone(),
        persistent_cost: Some(preset.spawn_score_to_use as i32),
        all_modifications: true,
        modifications: Vec::new(),
        force_weapon: Some(unit.weapon.clone()),
        group_name: None,
    })
}

fn strike_ucav_slot(input: &ExtraBattleSlotsInput<'_>) -> Option<ExtraBattleSlot> {
    if !input
        .strike_ucav_modes
        .iter()
        .any(|mode| mode == input.declaration.name)
    {
        return None;
    }
    let ucav = input
        .rules
        .strike_ucavs
        .iter()
        .find(|entry| entry.country == input.country)?;
    let vehicle = input.vehicles_by_name.get(&ucav.unit_name)?;
    let ucav_mrank = vehicle_mrank(
        vehicle,
        input.declaration.difficulty,
        input.declaration.required_class,
    );
    if input.session_max_mrank < ucav_mrank - input.strike_ucav_session_mrank_allowance {
        return None;
    }
    Some(ExtraBattleSlot {
        unit_name: ucav.unit_name.clone(),
        persistent_cost: Some(input.strike_ucav_spawn_score),
        all_modifications: true,
        modifications: Vec::new(),
        force_weapon: None,
        group_name: None,
    })
}

fn random_group_options(
    group: &RandomSpawnGroup,
    input: &ExtraBattleSlotsInput<'_>,
) -> Vec<RandomSpawnUnit> {
    if input.player_mrank < group.min_player_mrank {
        return Vec::new();
    }
    let (low, high) = random_window(group, input.player_mrank, input.session_max_mrank);
    let lineup: HashSet<&str> = input.slot_vehicles.iter().map(String::as_str).collect();
    let ranked: Vec<(&RandomSpawnUnit, i32)> = group
        .units
        .iter()
        .filter_map(|unit| {
            let vehicle = input.vehicles_by_name.get(&unit.unit_name)?;
            if lineup.contains(unit.unit_name.as_str()) {
                return None;
            }
            let mrank = vehicle_mrank(
                vehicle,
                input.declaration.difficulty,
                input.declaration.required_class,
            );
            (mrank <= high).then_some((unit, mrank))
        })
        .collect();
    let in_window: Vec<&RandomSpawnUnit> = ranked
        .iter()
        .filter(|(_, mrank)| *mrank >= low)
        .map(|(unit, _)| *unit)
        .collect();
    if !in_window.is_empty() {
        return in_window.into_iter().cloned().collect();
    }
    let Some(best) = ranked.iter().map(|(_, mrank)| *mrank).max() else {
        return Vec::new();
    };
    ranked
        .into_iter()
        .filter(|(_, mrank)| *mrank == best)
        .map(|(unit, _)| unit.clone())
        .collect()
}

fn random_window(
    group: &RandomSpawnGroup,
    player_mrank: i32,
    session_max_mrank: i32,
) -> (i32, i32) {
    let high = player_mrank
        .max(session_max_mrank - group.max_diff_between_top_unit_and_session_rank)
        .min(session_max_mrank - 1);
    (0.max(high - group.mranks_count), high)
}
