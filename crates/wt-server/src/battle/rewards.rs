//! Settles a battle report into rewards, row by row as the debriefing shows them.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-rewards.ts` (AGPL-3.0-or-later).

use crate::battle::boosters::{BattleBoosters, BoosterPercent, NO_BOOSTER};
use crate::battle::economy::{BattleEconomy, DebriefingRow, ExpEvent, PricedEvent};
use crate::battle::report::{BattleReport, ReportedCombatEvent};
use crate::battle::round_js;
use crate::datasets::{EconomyDifficulty, SkillBonusMetric};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RewardRow {
    Debriefing(DebriefingRow),
    BattleTime,
    TimedAward,
    Mission,
    Unlocks,
    ExpensesCompensation,
}

impl RewardRow {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debriefing(row) => row.as_str(),
            Self::BattleTime => "BattleTime",
            Self::TimedAward => "TimedAward",
            Self::Mission => "Mission",
            Self::Unlocks => "Unlocks",
            Self::ExpensesCompensation => "ExpensesCompensation",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RowRewards {
    pub count: i64,
    pub no_bonus_wp: i64,
    pub no_bonus_exp: i64,
    pub prem_acc_wp: i64,
    pub prem_acc_exp: i64,
    pub prem_mod_exp: i64,
    pub booster_wp: i64,
    pub booster_exp: i64,
}

pub fn empty_row_rewards() -> RowRewards {
    RowRewards::default()
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleRewards {
    pub vehicle: String,
    /// Seconds the player spent in this vehicle.
    pub session_time: f64,
    pub rows: Vec<(RewardRow, RowRewards)>,
    pub skill_bonus_exp: i64,
    pub wp_total: i64,
    pub exp_total: i64,
}

impl VehicleRewards {
    pub fn row(&self, row: RewardRow) -> Option<&RowRewards> {
        self.rows
            .iter()
            .find(|(key, _)| *key == row)
            .map(|(_, amounts)| amounts)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bonuses {
    pub prem_acc_wp: i64,
    pub prem_acc_exp: i64,
    pub prem_mod_exp: i64,
    pub booster_wp: i64,
    pub booster_exp: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettledEvent {
    pub event: ReportedCombatEvent,
    pub priced: PricedEvent,
    pub bonuses: Bonuses,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BattleRewards {
    pub win: bool,
    pub activity: f64,
    pub session_time: f64,
    pub battle_time: f64,
    pub vehicles: Vec<VehicleRewards>,
    pub events: Vec<SettledEvent>,
    pub skill_bonus_level: i32,
    pub wp_total: i64,
    pub exp_total: i64,
    pub exp_free: i64,
}

pub struct RewardContext<'a> {
    pub difficulty: EconomyDifficulty,
    /// The mode's economic name, which selects rank.blk ExpSkillBonus.
    pub economic_name: &'a str,
    pub premium_account: bool,
    /// The player's active boosters in this battle.
    pub boosters: &'a BattleBoosters,
}

fn add_vehicle_time(time_by_vehicle: &mut Vec<(String, f64)>, vehicle: &str, seconds: f64) {
    if let Some(entry) = time_by_vehicle.iter_mut().find(|(name, _)| name == vehicle) {
        entry.1 += seconds;
    } else {
        time_by_vehicle.push((vehicle.to_string(), seconds));
    }
}

fn rows_for<'a>(
    rows_by_vehicle: &'a mut Vec<(String, Vec<(RewardRow, RowRewards)>)>,
    vehicle: &str,
) -> &'a mut Vec<(RewardRow, RowRewards)> {
    if let Some(index) = rows_by_vehicle.iter().position(|(name, _)| name == vehicle) {
        return &mut rows_by_vehicle[index].1;
    }
    rows_by_vehicle.push((vehicle.to_string(), Vec::new()));
    &mut rows_by_vehicle.last_mut().expect("just pushed").1
}

fn row_amounts(rows: &mut Vec<(RewardRow, RowRewards)>, row: RewardRow) -> &mut RowRewards {
    if let Some(index) = rows.iter().position(|(key, _)| *key == row) {
        return &mut rows[index].1;
    }
    rows.push((row, empty_row_rewards()));
    &mut rows.last_mut().expect("just pushed").1
}

pub fn compute_battle_rewards<F: Fn(&str) -> bool>(
    report: &BattleReport,
    economy: &BattleEconomy,
    ctx: &RewardContext<'_>,
    has_talisman: F,
) -> BattleRewards {
    let win = report.outcome == crate::battle::report::BattleOutcomeKind::Win;
    let session_time = (report.session_end - report.session_start).max(0.0);
    let mut time_by_vehicle: Vec<(String, f64)> = Vec::new();
    for life in &report.lives {
        if economy.vehicle(&life.unit).is_none() {
            continue;
        }
        add_vehicle_time(&mut time_by_vehicle, &life.unit, life.end - life.start);
    }
    let battle_time: f64 = time_by_vehicle.iter().map(|(_, seconds)| *seconds).sum();
    let activity = if session_time > 0.0 {
        (battle_time / session_time).min(1.0)
    } else {
        0.0
    };
    let data = &economy.data;
    let multipliers = economy.multipliers();
    let bonuses_of = |vehicle: &str, wp: i64, exp: i64, booster: BoosterPercent| -> Bonuses {
        Bonuses {
            prem_acc_wp: if ctx.premium_account {
                ((wp as f64 * (data.premium_silver_lions_mul - 1.0)) + 0.5)
                    .floor()
                    .max(0.0) as i64
            } else {
                0
            },
            prem_acc_exp: if ctx.premium_account {
                round_js(exp as f64 * (data.premium_research_mul - 1.0))
            } else {
                0
            },
            prem_mod_exp: if has_talisman(vehicle) {
                round_js(exp as f64 * (data.talisman_research_mul - 1.0))
            } else {
                0
            },
            booster_wp: ((wp as f64 * booster.wp / 100.0) + 0.5).floor().max(0.0) as i64,
            booster_exp: ((exp as f64 * booster.rp / 100.0) + 0.5).floor().max(0.0) as i64,
        }
    };
    let mut rows_by_vehicle: Vec<(String, Vec<(RewardRow, RowRewards)>)> = Vec::new();
    for (vehicle, _) in &time_by_vehicle {
        rows_for(&mut rows_by_vehicle, vehicle);
    }
    let add = |rows_by_vehicle: &mut Vec<(String, Vec<(RewardRow, RowRewards)>)>,
               vehicle: &str,
               row: RewardRow,
               count: i64,
               wp: i64,
               exp: i64,
               booster: BoosterPercent|
     -> Bonuses {
        let bonuses = bonuses_of(vehicle, wp, exp, booster);
        let rows = rows_for(rows_by_vehicle, vehicle);
        let amounts = row_amounts(rows, row);
        amounts.count += count;
        amounts.no_bonus_wp += wp;
        amounts.no_bonus_exp += exp;
        amounts.prem_acc_wp += bonuses.prem_acc_wp;
        amounts.prem_acc_exp += bonuses.prem_acc_exp;
        amounts.prem_mod_exp += bonuses.prem_mod_exp;
        amounts.booster_wp += bonuses.booster_wp;
        amounts.booster_exp += bonuses.booster_exp;
        bonuses
    };

    let mut events = Vec::new();
    for event in &report.events {
        let Some(priced) = economy.price(&event.unit, ctx.difficulty, &event.fact) else {
            continue;
        };
        let booster = ctx.boosters.for_event(event);
        let bonuses = add(
            &mut rows_by_vehicle,
            &event.unit,
            RewardRow::Debriefing(priced.row),
            priced.count,
            priced.wp,
            priced.exp,
            booster,
        );
        events.push(SettledEvent {
            event: event.clone(),
            priced,
            bonuses,
        });
    }

    for (vehicle, seconds) in &time_by_vehicle {
        let veh = economy
            .vehicle(vehicle)
            .expect("checked when building times");
        let minutes = seconds / 60.0;
        let spans: Vec<(f64, f64)> = report
            .lives
            .iter()
            .filter(|life| &life.unit == vehicle)
            .map(|life| (life.start, life.end))
            .collect();
        let booster = ctx.boosters.over_spans(&spans);
        let time_wp = round_js(
            veh.battle_time_award.get(ctx.difficulty)
                * minutes
                * activity
                * multipliers.silver_lions,
        );
        let time_rp = round_js(
            *seconds
                * if win {
                    data.research_per_second_win
                } else {
                    data.research_per_second_playing
                }
                * veh.exp_mul
                * activity
                * multipliers.research_points,
        );
        if time_wp > 0 || time_rp > 0 {
            add(
                &mut rows_by_vehicle,
                vehicle,
                RewardRow::BattleTime,
                round_js(*seconds),
                time_wp,
                time_rp,
                booster,
            );
        }
        let timed_wp =
            round_js(veh.timed_award.get(ctx.difficulty) * minutes * multipliers.silver_lions);
        if timed_wp > 0 {
            add(
                &mut rows_by_vehicle,
                vehicle,
                RewardRow::TimedAward,
                1,
                timed_wp,
                0,
                booster,
            );
        }
    }

    let mission_awards: Vec<(String, i64, BoosterPercent)> = rows_by_vehicle
        .iter()
        .filter_map(|(vehicle, rows)| {
            let earned: i64 = rows.iter().map(|(_, a)| a.no_bonus_wp.max(0)).sum();
            let boosted: i64 = rows.iter().map(|(_, a)| a.booster_wp).sum();
            let mission_wp = round_js(earned as f64 * if win { data.win_k } else { data.defeat_k });
            if mission_wp <= 0 {
                return None;
            }
            let mission_booster = if earned > 0 {
                BoosterPercent {
                    wp: boosted as f64 / earned as f64 * 100.0,
                    rp: 0.0,
                }
            } else {
                NO_BOOSTER
            };
            Some((vehicle.clone(), mission_wp, mission_booster))
        })
        .collect();
    for (vehicle, mission_wp, mission_booster) in mission_awards {
        add(
            &mut rows_by_vehicle,
            &vehicle,
            RewardRow::Mission,
            1,
            mission_wp,
            0,
            mission_booster,
        );
    }

    let (skill_bonus_level, skill_bonus_percent) =
        skill_bonus(&report.events, economy, ctx.economic_name);
    let mut vehicles = Vec::new();
    for (vehicle, rows) in &rows_by_vehicle {
        let mut wp_total = 0;
        let mut base_exp = 0;
        let mut exp_total = 0;
        for (_, amounts) in rows {
            wp_total += amounts.no_bonus_wp + amounts.prem_acc_wp + amounts.booster_wp;
            base_exp += amounts.no_bonus_exp;
            exp_total += amounts.no_bonus_exp
                + amounts.prem_acc_exp
                + amounts.prem_mod_exp
                + amounts.booster_exp;
        }
        let skill_bonus_exp = round_js(base_exp as f64 * skill_bonus_percent / 100.0);
        exp_total += skill_bonus_exp;
        let session_time = time_by_vehicle
            .iter()
            .find(|(name, _)| name == vehicle)
            .map(|(_, seconds)| *seconds)
            .unwrap_or(0.0);
        vehicles.push(VehicleRewards {
            vehicle: vehicle.clone(),
            session_time,
            rows: rows.clone(),
            skill_bonus_exp,
            wp_total,
            exp_total,
        });
    }
    let wp_total = vehicles.iter().map(|vehicle| vehicle.wp_total).sum();
    let exp_total = vehicles.iter().map(|vehicle| vehicle.exp_total).sum();
    BattleRewards {
        win,
        activity,
        session_time,
        battle_time,
        vehicles,
        events,
        skill_bonus_level,
        wp_total,
        exp_total,
        exp_free: if data.free_research_divisor > 0.0 {
            round_js(exp_total as f64 / data.free_research_divisor)
        } else {
            0
        },
    }
}

fn skill_bonus(
    events: &[ReportedCombatEvent],
    economy: &BattleEconomy,
    economic_name: &str,
) -> (i32, f64) {
    let levels = economy
        .data
        .skill_bonus
        .get(economic_name)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut level = 0;
    let mut percent = 0.0;
    for rule in levels {
        let value = match rule.metric {
            SkillBonusMetric::Damage => events
                .iter()
                .map(|event| {
                    if event.fact.code == ExpEvent::UNIT_DAMAGE && !event.fact.friendly {
                        event.fact.damage as f64
                    } else {
                        0.0
                    }
                })
                .sum(),
            SkillBonusMetric::Kills => events
                .iter()
                .filter(|event| {
                    is_kill(event.fact.code) && event.fact.victim_is_player && !event.fact.friendly
                })
                .count() as f64,
        };
        if value >= rule.threshold {
            level = rule.level;
            percent = rule.bonus_percent;
        }
    }
    (level, percent)
}

fn is_kill(code: i32) -> bool {
    code == ExpEvent::KILL || code == ExpEvent::KILL_GROUND || code == ExpEvent::KILL_HUMAN
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::boosters::BattleBoosters;
    use crate::battle::economy::{BattleEconomy, RewardMultipliers};
    use crate::battle::economy_tuning::BattleEconomyTuning;
    use crate::battle::report::{BattleLife, BattleOutcomeKind, BattleReport, ReportedCombatEvent};
    use crate::datasets::{PerDifficulty, VehicleEconomy};
    use std::collections::HashMap;

    fn economy() -> BattleEconomy {
        let mut vehicles = HashMap::new();
        vehicles.insert(
            "v".to_string(),
            VehicleEconomy {
                unit_class: "exp_tank".to_string(),
                exp_mul: 1.0,
                reward_mul: PerDifficulty {
                    arcade: 1.0,
                    historical: 1.0,
                    simulation: 1.0,
                },
                battle_time_award: PerDifficulty {
                    arcade: 100.0,
                    historical: 100.0,
                    simulation: 100.0,
                },
                timed_award: PerDifficulty::default(),
            },
        );
        let data = crate::datasets::BattleEconomyData {
            vehicles,
            kill_silver_lions: 100.0,
            ai_kill_k: 0.5,
            win_k: 1.0,
            defeat_k: 0.5,
            premium_silver_lions_mul: 1.5,
            premium_research_mul: 1.5,
            talisman_research_mul: 1.25,
            silver_lions_class_factors: HashMap::from([("exp_tank".to_string(), 1.0)]),
            research_class_factors: HashMap::from([("exp_tank".to_string(), 1.0)]),
            research_per_second_win: 1.0,
            research_per_second_playing: 0.5,
            crew_exp_mul: PerDifficulty {
                arcade: 1.0,
                historical: 1.0,
                simulation: 1.0,
            },
            free_research_divisor: 10.0,
            skill_bonus: HashMap::from([(
                "ground".to_string(),
                vec![crate::datasets::SkillBonusLevel {
                    level: 1,
                    bonus_percent: 10.0,
                    threshold: 1.0,
                    metric: crate::datasets::SkillBonusMetric::Kills,
                }],
            )]),
        };
        BattleEconomy::new(
            data,
            BattleEconomyTuning::default(),
            RewardMultipliers {
                silver_lions: 1.0,
                research_points: 1.0,
            },
            Default::default(),
        )
    }

    fn report() -> BattleReport {
        BattleReport {
            session_id: "0000000000000001".to_string(),
            outcome: BattleOutcomeKind::Win,
            local_team: 1,
            team_a_score: 0,
            team_b_score: 0,
            session_start: 0.0,
            session_end: 120.0,
            local_player_id: 1,
            lives: vec![BattleLife {
                unit: "v".to_string(),
                start: 0.0,
                end: 120.0,
                died: false,
            }],
            events: vec![ReportedCombatEvent {
                time: 30.0,
                unit: "v".to_string(),
                victim: "enemy".to_string(),
                modifier: String::new(),
                fact: crate::battle::economy::CombatEventFact {
                    code: ExpEvent::KILL_GROUND,
                    exp_class: "exp_tank".to_string(),
                    victim_is_player: true,
                    friendly: false,
                    damage: 0,
                },
            }],
            feed: Vec::new(),
            players: Vec::new(),
            nuclear_strikes: Vec::new(),
            used_spares: HashMap::new(),
        }
    }

    #[test]
    fn battle_rewards_follow_the_event_time_mission_and_skill_formulas() {
        let economy = economy();
        let report = report();
        let boosters = BattleBoosters::new(
            &[],
            report.session_start,
            report.session_end,
            &report.events,
        );
        let rewards = compute_battle_rewards(
            &report,
            &economy,
            &RewardContext {
                difficulty: crate::datasets::EconomyDifficulty::Historical,
                economic_name: "ground",
                premium_account: false,
                boosters: &boosters,
            },
            |_| false,
        );
        assert!(rewards.win);
        assert_eq!(rewards.activity, 1.0);
        assert_eq!(rewards.session_time, 120.0);
        assert_eq!(rewards.battle_time, 120.0);
        assert_eq!(rewards.skill_bonus_level, 1);
        // event 100/180 wp, 180 exp; battle time 200 wp, 120 exp; mission 300 wp;
        // skill bonus 10% of 300 exp = 30.
        assert_eq!(rewards.wp_total, 600);
        assert_eq!(rewards.exp_total, 330);
        assert_eq!(rewards.exp_free, 33);
        assert_eq!(rewards.vehicles.len(), 1);
        assert_eq!(rewards.vehicles[0].skill_bonus_exp, 30);
        assert_eq!(rewards.events.len(), 1);
        assert_eq!(rewards.events[0].priced.wp, 100);
        assert_eq!(rewards.events[0].priced.exp, 180);
    }

    #[test]
    fn premium_and_talisman_add_percentages_to_each_row() {
        let economy = economy();
        let report = report();
        let boosters = BattleBoosters::new(
            &[],
            report.session_start,
            report.session_end,
            &report.events,
        );
        let rewards = compute_battle_rewards(
            &report,
            &economy,
            &RewardContext {
                difficulty: crate::datasets::EconomyDifficulty::Historical,
                economic_name: "ground",
                premium_account: true,
                boosters: &boosters,
            },
            |vehicle| vehicle == "v",
        );
        let vehicle = &rewards.vehicles[0];
        // premium SL 50% + 50% on event and battle time rows, 50% (round 50) mission booster effect;
        // premium RP 50% and talisman 25% on base exp (not on skill bonus).
        assert!(vehicle.wp_total > 600);
        assert!(vehicle.exp_total > 330);
        let skill = vehicle.skill_bonus_exp;
        assert_eq!(skill, 30);
        // Base exp 300: premium +150, talisman +75; total = 300 + 150 + 75 + 30 = 555.
        assert_eq!(vehicle.exp_total, 555);
    }
}
