//! Vehicle damage, automatic repair and premium expense compensation of a settled battle.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-repair.ts` (AGPL-3.0-or-later).

use wt_blk::BlkBlock;

use crate::battle::report::{BattleOutcomeKind, BattleReport};
use crate::battle::round_js;
use crate::game_modes::ModeDifficulty;
use crate::profile_rules::{
    can_afford, clear_vehicle_damage, consume_free_repair, pay, set_vehicle_damage,
    vehicle_condition, Price,
};
use crate::repair::RepairRules;

/// Seconds between a death and its kill log entry that still match.
const KILL_LOG_TOLERANCE_SEC: f64 = 2.0;
/// A life ending this close to the battle's end ended with the battle.
const BATTLE_END_TOLERANCE_SEC: f64 = 1.0;

pub fn repair_mode(difficulty: ModeDifficulty) -> &'static str {
    match difficulty {
        ModeDifficulty::Arcade => "Arcade",
        ModeDifficulty::Realistic => "Historical",
        ModeDifficulty::Simulator => "Simulation",
    }
}

pub fn game_mode_index(difficulty: ModeDifficulty) -> i32 {
    match difficulty {
        ModeDifficulty::Arcade => 1,
        ModeDifficulty::Realistic => 2,
        ModeDifficulty::Simulator => 3,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleDamage {
    pub vehicle: String,
    /// Condition after the battle and any free repair, before a paid repair.
    pub hp: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRepair {
    pub vehicle: String,
    /// Paid; negative when the player could not pay it and the vehicle stays damaged.
    pub cost: i64,
}

/// Damages the vehicles of the battle; returns each vehicle's condition after it.
pub fn damage_battle_vehicles(
    profile: &mut BlkBlock,
    report: &BattleReport,
    mode: &str,
    rules: &RepairRules,
    now: i64,
) -> Vec<VehicleDamage> {
    let mut costs: Vec<(String, i64)> = Vec::new();
    for life in &report.lives {
        let cost = life_cost(profile, report, life, mode, rules);
        if let Some(entry) = costs.iter_mut().find(|(unit, _)| unit == &life.unit) {
            entry.1 += cost;
        } else {
            costs.push((life.unit.clone(), cost));
        }
    }
    let game_mode_index = match mode {
        "Historical" => 2,
        "Simulation" => 3,
        _ => 1,
    };
    let mut damages = Vec::new();
    for (vehicle, cost) in costs {
        let full = rules.full_cost(profile, &vehicle, mode);
        let before = vehicle_condition(profile, &vehicle)
            .map(|condition| condition.hp)
            .unwrap_or(1.0);
        let hp = if full > 0 {
            (before - full.min(cost) as f64 / full as f64).max(0.0)
        } else {
            before
        };
        if hp < before {
            let allowance = rules
                .vehicle(&vehicle)
                .map(|vehicle| vehicle.free_repairs)
                .unwrap_or(0);
            if consume_free_repair(profile, &vehicle, allowance) {
                clear_vehicle_damage(profile, &vehicle);
                damages.push(VehicleDamage { vehicle, hp: 1.0 });
                continue;
            }
            set_vehicle_damage(profile, &vehicle, hp, game_mode_index, now);
        }
        damages.push(VehicleDamage { vehicle, hp });
    }
    damages
}

fn life_cost(
    profile: &BlkBlock,
    report: &BattleReport,
    life: &crate::battle::report::BattleLife,
    mode: &str,
    rules: &RepairRules,
) -> i64 {
    let full = rules.full_cost(profile, &life.unit, mode);
    if full <= 0 {
        return 0;
    }
    if !life.died {
        let ended_with_battle = report.outcome != BattleOutcomeKind::Running
            && life.end >= report.session_end - BATTLE_END_TOLERANCE_SEC;
        return if ended_with_battle { 0 } else { full };
    }
    if killed_by_ally(report, life.end) {
        return 0;
    }
    let minutes = ((life.end - life.start) / 60.0).ceil().max(1.0);
    full.min(round_js(
        rules.cost_per_minute(profile, &life.unit, mode) * minutes,
    ))
}

fn killed_by_ally(report: &BattleReport, time: f64) -> bool {
    report.feed.iter().any(|kill| {
        kill.victim == report.local_player_id
            && kill.killer >= 0
            && kill.killer != report.local_player_id
            && kill.killer_team == report.local_team
            && (kill.time - time).abs() <= KILL_LOG_TOLERANCE_SEC
    })
}

/// Pays the repair of each damaged vehicle the player can afford, in name order.
pub fn auto_repair_vehicles(
    profile: &mut BlkBlock,
    damages: &[VehicleDamage],
    rules: &RepairRules,
) -> Vec<AutoRepair> {
    let mut sorted: Vec<&VehicleDamage> = damages.iter().collect();
    sorted.sort_by(|a, b| a.vehicle.cmp(&b.vehicle));
    let mut repairs = Vec::new();
    for damage in sorted {
        let cost = rules.current_cost(profile, &damage.vehicle);
        if cost <= 0 {
            continue;
        }
        let price = Price {
            silver_lions: cost,
            golden_eagles: 0,
        };
        if can_afford(profile, price) {
            pay(profile, price);
            clear_vehicle_damage(profile, &damage.vehicle);
            repairs.push(AutoRepair {
                vehicle: damage.vehicle.clone(),
                cost,
            });
        } else {
            repairs.push(AutoRepair {
                vehicle: damage.vehicle.clone(),
                cost: -cost,
            });
        }
    }
    repairs
}

/// The premium account's compensation of the battle's expenses.
pub fn expenses_compensation(earned_without_penalties: i64, expenses: i64) -> i64 {
    (expenses - earned_without_penalties.max(0)).max(0)
}
