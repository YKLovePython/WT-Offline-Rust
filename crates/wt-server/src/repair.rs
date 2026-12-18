//! Vehicle repair costs and times, and free repair over time.
//!
//! Ported from WT-Offline `apps/server/src/repair` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::{find_block, find_param, BlkBlock, BlkValue};

use crate::datasets::{CrewRepairSkill, VehicleRepair, VehicleRepairData};
use crate::profile_rules::{
    clear_vehicle_damage, damage_time, damaged_vehicles, owns_modification, set_vehicle_damage,
    skill_level, specialization_of, vehicle_condition,
};
use crate::research::TechTree;

const HANGAR_REPAIR_SPEED_LOW: f64 = 1.0;
const HANGAR_REPAIR_SPEED_HIGH: f64 = 3.0;
const MIN_REPAIR_SPEED: f64 = 0.001;
const CREW_SKILL_PAGE: &str = "groundService";

fn repair_mode_of(last_game_mode: i32) -> &'static str {
    match last_game_mode {
        2 => "Historical",
        3 => "Simulation",
        _ => "Arcade",
    }
}

pub struct RepairRules {
    vehicles: HashMap<String, VehicleRepair>,
    no_crew_time_mul: f64,
    crew_skill: CrewRepairSkill,
}

impl RepairRules {
    pub fn new(data: &VehicleRepairData) -> Self {
        Self {
            vehicles: data
                .vehicles
                .iter()
                .map(|vehicle| (vehicle.name.clone(), vehicle.clone()))
                .collect(),
            no_crew_time_mul: data.no_crew_time_mul,
            crew_skill: data.crew_skill.clone(),
        }
    }

    /// The vehicle's repair data; `None` for vehicles that repair for free.
    pub fn vehicle(&self, name: &str) -> Option<&VehicleRepair> {
        self.vehicles.get(name)
    }

    fn mod_factor(&self, profile: &BlkBlock, data: &VehicleRepair, mode: &str) -> f64 {
        let mut factor = 1.0;
        for (modification, coefs) in &data.mod_coefs {
            if owns_modification(profile, &data.name, modification) {
                factor += coefs.get(mode);
            }
        }
        factor
    }

    pub fn full_cost(&self, profile: &BlkBlock, vehicle: &str, mode: &str) -> i64 {
        let Some(data) = self.vehicles.get(vehicle) else {
            return 0;
        };
        (data.cost.get(mode) * self.mod_factor(profile, data, mode)).trunc() as i64
    }

    pub fn cost_per_minute(&self, profile: &BlkBlock, vehicle: &str, mode: &str) -> f64 {
        let Some(data) = self.vehicles.get(vehicle) else {
            return 0.0;
        };
        data.cost_per_min.get(mode) * self.mod_factor(profile, data, mode)
    }

    pub fn current_cost(&self, profile: &BlkBlock, vehicle: &str) -> i64 {
        let Some(condition) = vehicle_condition(profile, vehicle) else {
            return 0;
        };
        if condition.hp >= 1.0 {
            return 0;
        }
        let full = self.full_cost(profile, vehicle, repair_mode_of(condition.last_game_mode));
        if full < 1 {
            return 0;
        }
        ((1.0 - condition.hp) * full as f64).trunc().max(1.0) as i64
    }

    /// Hours a free repair from wreck to intact takes in the vehicle's damage mode.
    pub fn full_repair_hours(
        &self,
        profile: &BlkBlock,
        tech_tree: &TechTree,
        vehicle: &str,
    ) -> f64 {
        let Some(data) = self.vehicles.get(vehicle) else {
            return 0.0;
        };
        let Some(condition) = vehicle_condition(profile, vehicle) else {
            return 0.0;
        };
        let mode = repair_mode_of(condition.last_game_mode);
        let factor = self.mod_factor(profile, data, mode);
        let scaled = |hours: f64| {
            if hours > 0.0 {
                hours * factor
            } else {
                hours
            }
        };
        let crew = crew_with_current(profile, vehicle);
        if let Some(crew) = crew {
            return (scaled(data.time_hours.get(mode))
                * self.crew_time_multiplier(crew, tech_tree, vehicle))
            .max(0.0);
        }
        let no_crew = scaled(data.no_crew_time_hours.get(mode));
        if no_crew >= 0.0 {
            return no_crew;
        }
        (scaled(data.time_hours.get(mode)) * self.no_crew_time_mul.max(1.0)).max(0.0)
    }

    fn crew_time_multiplier(&self, crew: &BlkBlock, tech_tree: &TechTree, vehicle: &str) -> f64 {
        let skill = &self.crew_skill;
        let qualification =
            skill
                .min_qualification
                .max(skill_level(crew, CREW_SKILL_PAGE, "repairRank"));
        let covered_rank = skill
            .ranks_by_qualification
            .get((qualification - 1).max(0) as usize)
            .copied()
            .filter(|rank| *rank > 0)
            .unwrap_or(qualification);
        let rank = tech_tree
            .vehicle(vehicle)
            .map(|vehicle| vehicle.rank)
            .unwrap_or(i32::MAX);
        if i64::from(rank) > covered_rank {
            return 1.0;
        }
        let slow = 1.0 / HANGAR_REPAIR_SPEED_LOW;
        let fast = 1.0 / HANGAR_REPAIR_SPEED_HIGH;
        let span = if skill.uses_specializations { 2.0 } else { 1.0 };
        let level = if skill.max_level > 0 {
            skill_level(crew, CREW_SKILL_PAGE, "repair") as f64 / skill.max_level as f64
        } else {
            0.0
        };
        let progress = (if skill.uses_specializations {
            specialization_share(skill, specialization_of(crew, vehicle))
        } else {
            0.0
        }) + level;
        let multiplier = if progress <= 0.0 {
            slow
        } else if progress < span {
            slow + progress * (fast - slow) / span
        } else {
            fast
        };
        1.0 / MIN_REPAIR_SPEED.max(1.0 / multiplier)
    }
}

fn specialization_share(skill: &CrewRepairSkill, specialization: i32) -> f64 {
    let adds = skill.specialization_adds;
    let total: f64 = adds.iter().sum();
    if total == 0.0 {
        return 0.0;
    }
    let reached: f64 = adds
        .iter()
        .enumerate()
        .filter(|(index, _)| *index as i32 <= specialization)
        .map(|(_, add)| *add)
        .sum();
    reached / total
}

pub fn crew_with_current<'a>(profile: &'a BlkBlock, vehicle: &str) -> Option<&'a BlkBlock> {
    let crews = find_block(profile, "crews")?;
    crews.blocks.iter().find(|crew| {
        find_block(crew, "aircrafts")
            .and_then(|aircrafts| find_param(aircrafts, "current"))
            .and_then(|param| match &param.value {
                BlkValue::String(value) => value.as_str(),
                _ => None,
            })
            == Some(vehicle)
    })
}

/// Free repair over time: a damaged vehicle not repaired for silver lions becomes intact
/// again after its full repair time, part by part.
pub fn repair_vehicles_over_time(
    profile: &mut BlkBlock,
    rules: &RepairRules,
    tech_tree: &TechTree,
    now: i64,
) {
    for vehicle in damaged_vehicles(profile) {
        let Some(condition) = vehicle_condition(profile, &vehicle) else {
            continue;
        };
        let since = damage_time(profile, &vehicle);
        let full_hours = rules.full_repair_hours(profile, tech_tree, &vehicle);
        if full_hours <= 0.0 {
            clear_vehicle_damage(profile, &vehicle);
            continue;
        }
        let Some(since) = since.filter(|since| *since <= now) else {
            set_vehicle_damage(
                profile,
                &vehicle,
                condition.hp,
                condition.last_game_mode,
                now,
            );
            continue;
        };
        let hours = (now - since) as f64 / crate::profile::TICKS_PER_HOUR as f64;
        let hp = condition.hp + hours / full_hours;
        if hp >= 1.0 {
            clear_vehicle_damage(profile, &vehicle);
        } else if hp > condition.hp {
            set_vehicle_damage(profile, &vehicle, hp, condition.last_game_mode, now);
        }
    }
}
