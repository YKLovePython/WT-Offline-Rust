//! Prices the local player's combat events: the one place battle rewards are computed.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-economy.ts` (AGPL-3.0-or-later).

use serde_json::{json, Map, Value};

use crate::battle::economy_tuning::{BattleEconomyTuning, ScoredEvent, VictimGroup};
use crate::battle::round_js;
use crate::datasets::{BattleEconomyData, EconomyDifficulty};
use crate::game_modes::ModeDifficulty;

/// EXP_EVENT_* codes the LocalMP host reports.
pub struct ExpEvent;

impl ExpEvent {
    pub const CAPTURE_ZONE: i32 = 2;
    pub const KILL: i32 = 5;
    pub const KILL_GROUND: i32 = 6;
    pub const ASSIST: i32 = 9;
    pub const CRITICAL_HIT: i32 = 10;
    pub const HIT: i32 = 13;
    pub const UNIT_DAMAGE: i32 = 24;
    pub const SEVERE_DAMAGE: i32 = 35;
    pub const KILL_HUMAN: i32 = 39;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DebriefingRow {
    AirKills,
    GroundKills,
    NavalKills,
    HumanKills,
    FriendlyKills,
    Assist,
    AirSevereDamage,
    ShipSevereDamage,
    Critical,
    Hit,
    Captures,
    AwardDamage,
}

impl DebriefingRow {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AirKills => "AirKills",
            Self::GroundKills => "GroundKills",
            Self::NavalKills => "NavalKills",
            Self::HumanKills => "HumanKills",
            Self::FriendlyKills => "FriendlyKills",
            Self::Assist => "Assist",
            Self::AirSevereDamage => "AirSevereDamage",
            Self::ShipSevereDamage => "ShipSevereDamage",
            Self::Critical => "Critical",
            Self::Hit => "Hit",
            Self::Captures => "Captures",
            Self::AwardDamage => "AwardDamage",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CombatEventFact {
    pub code: i32,
    pub exp_class: String,
    pub victim_is_player: bool,
    pub friendly: bool,
    pub damage: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PricedEvent {
    pub row: DebriefingRow,
    pub count: i64,
    pub wp: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RewardPair {
    pub wp: f64,
    pub exp: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RewardMultipliers {
    pub silver_lions: f64,
    pub research_points: f64,
}

pub fn economy_difficulty(difficulty: ModeDifficulty) -> EconomyDifficulty {
    match difficulty {
        ModeDifficulty::Arcade => EconomyDifficulty::Arcade,
        ModeDifficulty::Realistic => EconomyDifficulty::Historical,
        ModeDifficulty::Simulator => EconomyDifficulty::Simulation,
    }
}

pub struct BattleEconomy {
    pub data: BattleEconomyData,
    tuning: BattleEconomyTuning,
    multipliers: RewardMultipliers,
    premium_vehicles: std::collections::HashSet<String>,
}

impl BattleEconomy {
    pub fn new(
        data: BattleEconomyData,
        tuning: BattleEconomyTuning,
        multipliers: RewardMultipliers,
        premium_vehicles: std::collections::HashSet<String>,
    ) -> Self {
        Self {
            data,
            tuning,
            multipliers,
            premium_vehicles,
        }
    }

    /// Premium vehicles earn the talisman research bonus without a talisman.
    pub fn is_premium_vehicle(&self, name: &str) -> bool {
        self.premium_vehicles.contains(name)
    }

    pub fn multipliers(&self) -> RewardMultipliers {
        self.multipliers
    }

    pub fn vehicle(&self, name: &str) -> Option<&crate::datasets::VehicleEconomy> {
        self.data.vehicles.get(name)
    }

    pub fn victim_group(&self, exp_class: &str) -> VictimGroup {
        self.tuning
            .victim_groups
            .get(exp_class)
            .copied()
            .unwrap_or(VictimGroup::Ground)
    }

    /// Reward of one event before the victim's class factor; `None` for an event that pays nothing.
    pub fn base_reward(
        &self,
        vehicle: &str,
        difficulty: EconomyDifficulty,
        code: i32,
        group: VictimGroup,
    ) -> Option<RewardPair> {
        let economy = self.vehicle(vehicle)?;
        let score = self.score(code, group)?;
        let reference = self
            .tuning
            .reference_score
            .get(&if code == ExpEvent::UNIT_DAMAGE {
                VictimGroup::Naval
            } else {
                group
            })
            .copied()
            .unwrap_or(1.0);
        if reference == 0.0 {
            return None;
        }
        Some(RewardPair {
            wp: self.data.kill_silver_lions
                * economy.reward_mul.get(difficulty)
                * (score / reference)
                * self.multipliers.silver_lions,
            exp: score * economy.exp_mul * self.multipliers.research_points,
        })
    }

    pub fn price(
        &self,
        vehicle: &str,
        difficulty: EconomyDifficulty,
        fact: &CombatEventFact,
    ) -> Option<PricedEvent> {
        let economy = self.vehicle(vehicle)?;
        let is_capture = fact.code == ExpEvent::CAPTURE_ZONE;
        let group = if is_capture {
            self.victim_group(&economy.unit_class)
        } else {
            self.victim_group(&fact.exp_class)
        };
        let row = debriefing_row(fact, group)?;
        let base = self.base_reward(vehicle, difficulty, fact.code, group)?;
        let count = if fact.code == ExpEvent::UNIT_DAMAGE {
            fact.damage.max(0)
        } else {
            1
        };
        let ai = if is_capture || fact.victim_is_player {
            1.0
        } else {
            self.data.ai_kill_k
        };
        let sl_class = if is_capture {
            1.0
        } else {
            self.data
                .silver_lions_class_factors
                .get(&fact.exp_class)
                .copied()
                .unwrap_or(1.0)
        };
        let rp_class = if is_capture {
            1.0
        } else {
            self.data
                .research_class_factors
                .get(&fact.exp_class)
                .copied()
                .unwrap_or(1.0)
        };
        if fact.friendly {
            return Some(PricedEvent {
                row: DebriefingRow::FriendlyKills,
                count: 1,
                wp: -round_js(base.wp * sl_class * ai * self.tuning.friendly_kill_penalty_mul),
                exp: 0,
            });
        }
        Some(PricedEvent {
            row,
            count,
            wp: round_js(base.wp * sl_class * ai * count as f64),
            exp: round_js(base.exp * rp_class * ai * count as f64),
        })
    }

    pub fn banner_params_json(&self, vehicles: &[String], difficulty: EconomyDifficulty) -> Value {
        let mut table = Map::new();
        for name in vehicles {
            let Some(economy) = self.vehicle(name) else {
                continue;
            };
            if table.contains_key(name) {
                continue;
            }
            let mut entries = Map::new();
            for code in [
                ExpEvent::CAPTURE_ZONE,
                ExpEvent::KILL,
                ExpEvent::KILL_GROUND,
                ExpEvent::ASSIST,
                ExpEvent::CRITICAL_HIT,
                ExpEvent::HIT,
                ExpEvent::UNIT_DAMAGE,
                ExpEvent::SEVERE_DAMAGE,
                ExpEvent::KILL_HUMAN,
            ] {
                let groups: Vec<&str> = if code == ExpEvent::CAPTURE_ZONE {
                    vec!["own"]
                } else {
                    vec!["ground", "air", "naval", "human"]
                };
                for group in groups {
                    let price_group = if group == "own" {
                        self.victim_group(&economy.unit_class)
                    } else {
                        match group {
                            "air" => VictimGroup::Air,
                            "naval" => VictimGroup::Naval,
                            "human" => VictimGroup::Human,
                            _ => VictimGroup::Ground,
                        }
                    };
                    if let Some(base) = self.base_reward(name, difficulty, code, price_group) {
                        entries.insert(
                            format!("{code}:{group}"),
                            json!([
                                crate::battle::js_number(base.wp),
                                crate::battle::js_number(base.exp)
                            ]),
                        );
                    }
                }
            }
            table.insert(name.clone(), Value::Object(entries));
        }
        let groups: Map<String, Value> = self
            .tuning
            .victim_groups
            .iter()
            .map(|(class, group)| (class.clone(), json!(group.as_str())))
            .collect();
        let sl_class: Map<String, Value> = self
            .data
            .silver_lions_class_factors
            .iter()
            .map(|(key, value)| (key.clone(), crate::battle::js_number(*value)))
            .collect();
        let rp_class: Map<String, Value> = self
            .data
            .research_class_factors
            .iter()
            .map(|(key, value)| (key.clone(), crate::battle::js_number(*value)))
            .collect();
        json!({
            "vehicles": table,
            "groups": groups,
            "slClass": sl_class,
            "rpClass": rp_class,
            "aiKillK": crate::battle::js_number(self.data.ai_kill_k),
            "friendlyKillPenaltyMul": crate::battle::js_number(self.tuning.friendly_kill_penalty_mul),
        })
    }

    /// Scoreboard score of each combat event, for `customScoreParams` in mission settings.
    pub fn mission_scores(&self) -> Vec<(String, f64)> {
        let mut scores = Vec::new();
        for group in VictimGroup::ALL {
            let event_scores = self.tuning.event_scores.get(&group);
            for event in ScoredEvent::ALL {
                let value = event_scores
                    .and_then(|table| table.get(&event))
                    .copied()
                    .unwrap_or(0.0);
                scores.push((
                    format!("wtoScore_{}_{}", event.as_str(), group.as_str()),
                    value,
                ));
            }
            let capture = self
                .tuning
                .capture_zone_score
                .get(&group)
                .copied()
                .unwrap_or(0.0);
            scores.push((format!("wtoScore_capture_{}", group.as_str()), capture));
        }
        scores.push((
            "wtoScore_damagePerPoint".to_string(),
            self.tuning.naval_damage_score_per_point,
        ));
        scores.push(("wtoScore_aiMul".to_string(), self.data.ai_kill_k));
        scores
    }

    fn score(&self, code: i32, group: VictimGroup) -> Option<f64> {
        let scored = |event: ScoredEvent| {
            self.tuning
                .event_scores
                .get(&group)
                .and_then(|table| table.get(&event))
                .copied()
        };
        match code {
            ExpEvent::KILL | ExpEvent::KILL_GROUND | ExpEvent::KILL_HUMAN => {
                scored(ScoredEvent::Kill)
            }
            ExpEvent::ASSIST => scored(ScoredEvent::Assist),
            ExpEvent::CRITICAL_HIT => scored(ScoredEvent::CriticalHit),
            ExpEvent::HIT => scored(ScoredEvent::Hit),
            ExpEvent::SEVERE_DAMAGE => scored(ScoredEvent::SevereDamage),
            ExpEvent::CAPTURE_ZONE => self.tuning.capture_zone_score.get(&group).copied(),
            ExpEvent::UNIT_DAMAGE => Some(self.tuning.naval_damage_score_per_point),
            _ => None,
        }
    }
}

fn debriefing_row(fact: &CombatEventFact, group: VictimGroup) -> Option<DebriefingRow> {
    match fact.code {
        ExpEvent::KILL | ExpEvent::KILL_GROUND | ExpEvent::KILL_HUMAN => {
            if fact.friendly {
                Some(DebriefingRow::FriendlyKills)
            } else {
                Some(match group {
                    VictimGroup::Air => DebriefingRow::AirKills,
                    VictimGroup::Naval => DebriefingRow::NavalKills,
                    VictimGroup::Human => DebriefingRow::HumanKills,
                    VictimGroup::Ground => DebriefingRow::GroundKills,
                })
            }
        }
        ExpEvent::ASSIST => Some(DebriefingRow::Assist),
        ExpEvent::CRITICAL_HIT => Some(DebriefingRow::Critical),
        ExpEvent::HIT => Some(DebriefingRow::Hit),
        ExpEvent::SEVERE_DAMAGE => Some(if group == VictimGroup::Naval {
            DebriefingRow::ShipSevereDamage
        } else {
            DebriefingRow::AirSevereDamage
        }),
        ExpEvent::CAPTURE_ZONE => Some(DebriefingRow::Captures),
        ExpEvent::UNIT_DAMAGE => Some(DebriefingRow::AwardDamage),
        _ => None,
    }
}
