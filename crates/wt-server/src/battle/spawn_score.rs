//! Static spawn scores for the player's Ground Realistic lineup and support vehicles.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-spawn-score.ts` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use crate::battle::extra_slots::ExtraBattleSlot;
use crate::battle::ranks::vehicle_mrank;
use crate::datasets::{CatalogueVehicle, SpawnScoreRules};

#[derive(Debug, Clone, PartialEq)]
pub struct BattleSpawnScore {
    pub max_score: i32,
    pub unit_costs: HashMap<String, i32>,
}

fn spawn_type_of_type(vehicle_type: Option<&str>) -> &'static str {
    match vehicle_type {
        Some("Aircraft") | Some("Helicopter") => "Air",
        Some("Tank") => "Tank",
        Some("Ship") | Some("Boat") => "Ship",
        Some("Human") => "Human",
        Some("Transport") => "Transport",
        _ => "Invalid",
    }
}

pub fn battle_spawn_score(
    lineup: &[String],
    extra_slots: &[ExtraBattleSlot],
    session_max_mrank: i32,
    vehicles: &HashMap<String, CatalogueVehicle>,
    rules: &SpawnScoreRules,
) -> BattleSpawnScore {
    let override_params = rules.overrides.iter().find(|override_params| {
        session_max_mrank >= override_params.min_mrank
            && session_max_mrank <= override_params.max_mrank
    });
    let mut params: HashMap<String, f64> = HashMap::new();
    params.extend(rules.common.iter().map(|(k, v)| (k.clone(), *v)));
    params.extend(
        rules
            .tank_historical
            .class_costs
            .iter()
            .map(|(k, v)| (k.clone(), *v)),
    );
    params.extend(
        rules
            .tank_historical
            .parameters
            .iter()
            .map(|(k, v)| (k.clone(), *v)),
    );
    if let Some(override_params) = override_params {
        params.extend(
            override_params
                .class_costs
                .iter()
                .map(|(k, v)| (k.clone(), *v)),
        );
        params.extend(
            override_params
                .parameters
                .iter()
                .map(|(k, v)| (k.clone(), *v)),
        );
    }
    let base = params
        .get("base_respawn_points_coef")
        .copied()
        .unwrap_or(450.0);
    let max_score = crate::battle::round_js(
        (base * params.get("maxRespawnPointsMul").copied().unwrap_or(1.0)).max(0.0),
    ) as i32;
    let max_br_diff = params.get("max_br_diff").copied().unwrap_or(1.0);
    let session_br = battle_rating(session_max_mrank);
    let mut unit_costs = HashMap::new();
    let mut all_units: Vec<&str> = lineup.iter().map(String::as_str).collect();
    all_units.extend(extra_slots.iter().map(|slot| slot.unit_name.as_str()));
    let mut seen = HashSet::new();
    for unit in all_units {
        if unit.is_empty() || !seen.insert(unit.to_string()) {
            continue;
        }
        let vehicle = vehicles.get(unit);
        let unit_class = vehicle
            .map(|vehicle| vehicle.unit_class.as_str())
            .filter(|class| !class.is_empty())
            .unwrap_or("exp_zero");
        let multiplier = params
            .get(unit)
            .or_else(|| params.get(unit_class))
            .copied()
            .unwrap_or(0.0);
        if multiplier <= 0.0 {
            unit_costs.insert(unit.to_string(), 0);
            continue;
        }
        let vehicle_type = crate::research::vehicle_type_of_class(unit_class);
        let spawn_type = if unit_class == "exp_ai_sam_tracking_radar" {
            "Tank"
        } else {
            spawn_type_of_type(vehicle_type)
        };
        let rank = vehicle
            .map(|vehicle| {
                vehicle_mrank(
                    vehicle,
                    crate::game_modes::ModeDifficulty::Realistic,
                    crate::game_modes::UnitClass::Tank,
                )
            })
            .unwrap_or(session_max_mrank);
        let br_diff = (session_br - battle_rating(rank)).max(0.0).min(max_br_diff);
        let discount = if max_br_diff > 0.0 {
            params
                .get(&format!("br_diff_mul_{spawn_type}"))
                .copied()
                .unwrap_or(0.0)
                * br_diff
                / max_br_diff
        } else {
            0.0
        };
        let steps = crate::battle::round_js(base * multiplier * (1.0 - discount) / 10.0);
        unit_costs.insert(unit.to_string(), (steps.max(1) * 10) as i32);
    }
    for slot in extra_slots {
        if let Some(cost) = slot.persistent_cost.filter(|cost| *cost > 0) {
            unit_costs.insert(slot.unit_name.clone(), cost);
        }
    }
    BattleSpawnScore {
        max_score,
        unit_costs,
    }
}

fn battle_rating(mrank: i32) -> f64 {
    ((f64::from(mrank) / 3.0 + 1.0) * 10.0).round() / 10.0
}
