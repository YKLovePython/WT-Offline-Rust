//! Authentic nation coalition pairing for Arcade, Realistic, and Simulator battles.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-coalitions.ts` (AGPL-3.0-or-later).

use std::collections::HashSet;

use crate::battle::random_below;
use crate::battle::ranks::{strip_country_prefix, unit_class_of_exp_class, vehicle_mrank};
use crate::battle::tuning::BattleTuning;
use crate::datasets::CatalogueVehicle;
use crate::game_modes::{ModeDifficulty, UnitClass};

const SIM_WW2_ALLIES: &[&str] = &["usa", "ussr", "britain", "china", "france", "israel"];
const SIM_WW2_AXIS: &[&str] = &["germany", "japan", "italy", "sweden"];
const SIM_CW_WEST: &[&str] = &[
    "usa", "germany", "britain", "japan", "italy", "france", "sweden", "israel",
];
const SIM_CW_EAST: &[&str] = &["ussr", "china"];

pub struct CoalitionPairingInput<'a> {
    pub vehicles: &'a [CatalogueVehicle],
    pub known_countries: &'a [String],
    pub player_country: &'a str,
    pub difficulty: ModeDifficulty,
    pub required_class: UnitClass,
    pub player_mrank: i32,
    pub min_mrank: i32,
    pub max_mrank: i32,
    pub tuning: &'a BattleTuning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoalitionPairing {
    pub player_team: i32,
    pub country_allies: String,
    pub country_axis: String,
    pub countries_allies: Vec<String>,
    pub countries_axis: Vec<String>,
    pub symmetric_teams: bool,
}

struct TeamSides {
    player_side: Vec<String>,
    enemy_side: Vec<String>,
    symmetric_teams: bool,
}

pub fn select_battle_coalitions(input: &CoalitionPairingInput<'_>) -> CoalitionPairing {
    let player_country = strip_country_prefix(input.player_country).to_string();
    let eligible = eligible_countries_for_bracket(input, &player_country);
    let player_team = if random_below(2) == 0 { 1 } else { 2 };
    let sides = match input.difficulty {
        ModeDifficulty::Arcade => build_arcade_sides(&eligible, &player_country),
        ModeDifficulty::Simulator => build_simulator_sides(
            &eligible,
            &player_country,
            input.player_mrank,
            input.tuning.sim_cold_war_min_mrank,
        ),
        ModeDifficulty::Realistic => build_realistic_sides(
            &eligible,
            &player_country,
            input.required_class,
            input.tuning,
        ),
    };
    let (countries_allies, countries_axis) = if player_team == 1 {
        (sides.player_side.clone(), sides.enemy_side.clone())
    } else {
        (sides.enemy_side.clone(), sides.player_side.clone())
    };
    CoalitionPairing {
        player_team,
        country_allies: countries_allies
            .first()
            .cloned()
            .unwrap_or_else(|| player_country.clone()),
        country_axis: countries_axis
            .first()
            .cloned()
            .unwrap_or_else(|| player_country.clone()),
        countries_allies,
        countries_axis,
        symmetric_teams: sides.symmetric_teams,
    }
}

fn eligible_countries_for_bracket(
    input: &CoalitionPairingInput<'_>,
    player_country: &str,
) -> Vec<String> {
    let mut known_bare: Vec<String> = Vec::new();
    for country in input.known_countries {
        let bare = strip_country_prefix(country);
        if !bare.is_empty() && !known_bare.iter().any(|known| known == bare) {
            known_bare.push(bare.to_string());
        }
    }
    let known_set: HashSet<&str> = known_bare.iter().map(String::as_str).collect();
    let mut in_window: HashSet<String> = HashSet::new();
    let mut in_class: HashSet<String> = HashSet::new();
    for vehicle in input.vehicles {
        if !is_standard_tree_vehicle(vehicle, input.required_class) {
            continue;
        }
        let bare = strip_country_prefix(&vehicle.country);
        if !known_set.contains(bare) {
            continue;
        }
        in_class.insert(bare.to_string());
        let mrank = vehicle_mrank(vehicle, input.difficulty, input.required_class);
        if mrank >= input.min_mrank && mrank <= input.max_mrank {
            in_window.insert(bare.to_string());
        }
    }
    in_window.insert(player_country.to_string());
    if in_window.len() >= 2 {
        return known_bare
            .into_iter()
            .filter(|country| in_window.contains(country))
            .collect();
    }
    in_class.insert(player_country.to_string());
    if in_class.len() >= 2 {
        return known_bare
            .into_iter()
            .filter(|country| in_class.contains(country))
            .collect();
    }
    if known_bare.iter().any(|country| country == player_country) {
        known_bare
    } else {
        let mut result = vec![player_country.to_string()];
        result.extend(known_bare);
        result
    }
}

fn is_standard_tree_vehicle(vehicle: &CatalogueVehicle, required_class: UnitClass) -> bool {
    vehicle.in_tech_tree
        && !vehicle.only_shown_when_owned
        && !vehicle.premium_pack
        && !vehicle.gift
        && !vehicle.event
        && vehicle.research_type.is_none()
        && unit_class_of_exp_class(&vehicle.unit_class) == Some(required_class)
}

fn build_arcade_sides(eligible: &[String], player_country: &str) -> TeamSides {
    let player_side = place_first(&shuffle(eligible), player_country);
    let enemy_side = shuffle(eligible);
    TeamSides {
        player_side,
        enemy_side,
        symmetric_teams: true,
    }
}

fn build_simulator_sides(
    eligible: &[String],
    player_country: &str,
    player_mrank: i32,
    cold_war_min_mrank: i32,
) -> TeamSides {
    let eligible_set: HashSet<&str> = eligible.iter().map(String::as_str).collect();
    let bloc_a_source = if player_mrank < cold_war_min_mrank {
        SIM_WW2_ALLIES
    } else {
        SIM_CW_WEST
    };
    let bloc_b_source = if player_mrank < cold_war_min_mrank {
        SIM_WW2_AXIS
    } else {
        SIM_CW_EAST
    };
    let bloc_a: Vec<String> = bloc_a_source
        .iter()
        .filter(|country| eligible_set.contains(**country))
        .map(|country| (*country).to_string())
        .collect();
    let bloc_b: Vec<String> = bloc_b_source
        .iter()
        .filter(|country| eligible_set.contains(**country))
        .map(|country| (*country).to_string())
        .collect();
    let player_in_b = bloc_b.iter().any(|country| country == player_country);
    let mut raw_player_bloc = if player_in_b {
        bloc_b.clone()
    } else {
        bloc_a.clone()
    };
    let raw_enemy_bloc = if player_in_b { bloc_a } else { bloc_b };
    if !raw_player_bloc
        .iter()
        .any(|country| country == player_country)
    {
        raw_player_bloc.insert(0, player_country.to_string());
    }
    let mut player_others: Vec<String> = shuffle(
        &raw_player_bloc
            .into_iter()
            .filter(|country| country != player_country)
            .collect::<Vec<_>>(),
    );
    let mut enemy_side: Vec<String> = shuffle(
        &raw_enemy_bloc
            .into_iter()
            .filter(|country| country != player_country)
            .collect::<Vec<_>>(),
    );
    if enemy_side.is_empty() && !player_others.is_empty() {
        enemy_side = vec![player_others.pop().expect("non-empty")];
    }
    if enemy_side.is_empty() {
        let fallback = eligible
            .iter()
            .find(|country| country.as_str() != player_country)
            .cloned()
            .unwrap_or_else(|| player_country.to_string());
        enemy_side = vec![fallback];
    }
    let mut player_side = vec![player_country.to_string()];
    player_side.extend(player_others);
    TeamSides {
        player_side,
        enemy_side,
        symmetric_teams: false,
    }
}

fn build_realistic_sides(
    eligible: &[String],
    player_country: &str,
    required_class: UnitClass,
    tuning: &BattleTuning,
) -> TeamSides {
    let mixed_chance = match required_class {
        UnitClass::Tank => tuning.rb_ground_mixed_chance,
        UnitClass::Ship => tuning.rb_naval_mixed_chance,
        _ => tuning.rb_air_mixed_chance,
    };
    let roll = random_below(1_000_000) as f64 / 1_000_000.0;
    if roll >= mixed_chance && eligible.len() >= 2 {
        build_disjoint_realistic_sides(eligible, player_country, tuning)
    } else {
        build_mixed_realistic_sides(eligible, player_country, tuning)
    }
}

fn build_disjoint_realistic_sides(
    eligible: &[String],
    player_country: &str,
    tuning: &BattleTuning,
) -> TeamSides {
    let others = shuffle(
        &eligible
            .iter()
            .filter(|country| country.as_str() != player_country)
            .cloned()
            .collect::<Vec<_>>(),
    );
    let total = eligible.len() as i32;
    let min_c = tuning.rb_coalition_min_countries;
    let max_c = tuning.rb_coalition_max_countries;
    let player_max = if total >= min_c * 2 {
        max_c.min(total - min_c)
    } else {
        max_c.min(total - 1)
    };
    let player_min = if total >= min_c * 2 {
        min_c.min(player_max)
    } else {
        1
    };
    let player_count = random_range_inclusive(player_min, player_max);
    let remaining = total - player_count;
    let enemy_max = max_c.min(remaining);
    let enemy_min = min_c.min(enemy_max);
    let enemy_count = random_range_inclusive(enemy_min, enemy_max);
    let take = |start: usize, count: usize| -> Vec<String> {
        others.iter().skip(start).take(count).cloned().collect()
    };
    let mut player_side = vec![player_country.to_string()];
    player_side.extend(take(0, (player_count - 1).max(0) as usize));
    let enemy_side = take(
        (player_count - 1).max(0) as usize,
        enemy_count.max(0) as usize,
    );
    TeamSides {
        player_side,
        enemy_side,
        symmetric_teams: false,
    }
}

fn build_mixed_realistic_sides(
    eligible: &[String],
    player_country: &str,
    tuning: &BattleTuning,
) -> TeamSides {
    if eligible.len() < 2 || random_below(2) == 0 {
        return build_arcade_sides(eligible, player_country);
    }
    let total = eligible.len() as i32;
    let min_count = tuning.rb_coalition_min_countries.min(total);
    let max_count = tuning.rb_coalition_max_countries.min(total);
    let player_count = random_range_inclusive(min_count, max_count);
    let enemy_count = random_range_inclusive(min_count, max_count);
    let others = shuffle(
        &eligible
            .iter()
            .filter(|country| country.as_str() != player_country)
            .cloned()
            .collect::<Vec<_>>(),
    );
    let mut player_side = vec![player_country.to_string()];
    player_side.extend(
        others
            .iter()
            .take((player_count - 1).max(0) as usize)
            .cloned(),
    );
    let shared = player_side[random_below(player_side.len())].clone();
    let mut enemy_pool: Vec<String> = eligible
        .iter()
        .filter(|country| **country != shared)
        .cloned()
        .collect();
    enemy_pool = shuffle(&enemy_pool);
    let mut enemy_side = vec![shared];
    enemy_side.extend(
        enemy_pool
            .into_iter()
            .take((enemy_count - 1).max(0) as usize),
    );
    enemy_side = shuffle(&enemy_side);
    let symmetric_teams = same_country_set(&player_side, &enemy_side);
    TeamSides {
        player_side,
        enemy_side,
        symmetric_teams,
    }
}

fn place_first(countries: &[String], first: &str) -> Vec<String> {
    let mut result = vec![first.to_string()];
    result.extend(
        countries
            .iter()
            .filter(|country| country.as_str() != first)
            .cloned(),
    );
    result
}

fn same_country_set(a: &[String], b: &[String]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let set_b: HashSet<&str> = b.iter().map(String::as_str).collect();
    a.iter().all(|item| set_b.contains(item.as_str()))
}

fn random_range_inclusive(min: i32, max: i32) -> i32 {
    if max <= min {
        min
    } else {
        min + random_below((max - min + 1) as usize) as i32
    }
}

fn shuffle<T: Clone>(items: &[T]) -> Vec<T> {
    let mut copy = items.to_vec();
    if copy.len() < 2 {
        return copy;
    }
    for i in (1..copy.len()).rev() {
        let j = random_below(i + 1);
        copy.swap(i, j);
    }
    copy
}
