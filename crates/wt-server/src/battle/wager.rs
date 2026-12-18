//! How one battle moves the player's wager (wager items, config/items.blk wagerParams).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-wager.ts` (AGPL-3.0-or-later).

use crate::battle::economy::ExpEvent;
use crate::battle::report::ReportedCombatEvent;
use crate::battle::round_js;
use crate::datasets::{
    streak_params_of, EconomyDifficulty, StreakCondition, StreakParams, StreakValue,
};
use crate::items::{StreakMode, WagerDefinition};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WagerStageResult {
    WagerStageWin,
    WagerStageFail,
    WagerWin,
    WagerFail,
}

impl WagerStageResult {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WagerStageWin => "WagerStageWin",
            Self::WagerStageFail => "WagerStageFail",
            Self::WagerWin => "WagerWin",
            Self::WagerFail => "WagerFail",
        }
    }
}

pub struct WagerBattleFacts<'a> {
    pub won: bool,
    pub events: &'a [ReportedCombatEvent],
    /// Ids of the battle awards earned, hidden ones included.
    pub awards: &'a std::collections::HashMap<String, i64>,
    pub difficulty: EconomyDifficulty,
    pub mission_name: &'a str,
    pub random_battle: bool,
    /// Ranks of the vehicles in the battle country's crew slots.
    pub lineup_ranks: &'a [i32],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WagerState {
    pub stake: i64,
    pub num_wins: i64,
    pub num_battles: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WagerRewardPayout {
    pub rp: i64,
    pub free_rp: i64,
    pub wp: i64,
    pub gold: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WagerBattleOutcome {
    pub result: WagerStageResult,
    pub num_wins: i64,
    pub num_battles: i64,
    pub num_fails: i64,
    pub ended: bool,
    /// Paid when the wager ended.
    pub reward: WagerRewardPayout,
}

fn conditions_of(mode: &StreakMode) -> Vec<StreakCondition> {
    mode.raw
        .blocks
        .iter()
        .filter(|child| child.name == "condition")
        .map(|condition| {
            let params = streak_params_of(condition);
            let condition_type = params
                .get("type")
                .and_then(|values| values.first())
                .and_then(StreakValue::as_str)
                .unwrap_or("")
                .to_string();
            StreakCondition {
                condition_type,
                params,
            }
        })
        .collect()
}

fn number_param(p: &StreakParams, name: &str) -> Option<f64> {
    p.get(name)
        .and_then(|values| values.first())
        .and_then(StreakValue::as_number)
}

fn bool_param(p: &StreakParams, name: &str) -> Option<bool> {
    p.get(name)
        .and_then(|values| values.first())
        .and_then(StreakValue::as_bool)
}

fn kill_codes(code: i32) -> bool {
    matches!(
        code,
        ExpEvent::KILL | ExpEvent::KILL_GROUND | ExpEvent::KILL_HUMAN
    )
}

pub fn wager_battle(
    def: &WagerDefinition,
    state: &WagerState,
    facts: &WagerBattleFacts<'_>,
) -> Option<WagerBattleOutcome> {
    if !is_counted(def, facts) {
        return None;
    }
    let stage_won = is_stage_won(def, facts);
    let num_wins = state.num_wins + i64::from(stage_won);
    let num_battles = state.num_battles + 1;
    let num_fails = num_battles - num_wins;
    let won = def.max_wins > 0 && num_wins >= def.max_wins;
    let failed = !won && def.max_fails > 0 && num_fails >= def.max_fails;
    let ended = won || failed;
    Some(WagerBattleOutcome {
        result: if won {
            WagerStageResult::WagerWin
        } else if failed {
            WagerStageResult::WagerFail
        } else if stage_won {
            WagerStageResult::WagerStageWin
        } else {
            WagerStageResult::WagerStageFail
        },
        num_wins,
        num_battles,
        num_fails,
        ended,
        reward: if ended {
            wager_reward(def, num_wins, state.stake)
        } else {
            WagerRewardPayout::default()
        },
    })
}

pub fn wager_reward(def: &WagerDefinition, stages: i64, stake: i64) -> WagerRewardPayout {
    let entry = def
        .rewards
        .iter()
        .rev()
        .find(|reward| reward.stage <= stages);
    if entry.is_none() || stages < 1 {
        return WagerRewardPayout::default();
    }
    let mut payout = WagerRewardPayout::default();
    let apply = |terms: Option<[f64; 3]>| -> i64 {
        let Some([a, b, c]) = terms else {
            return 0;
        };
        let value = round_js(a * stake as f64 * (stages as f64).powf(b) + c);
        value.max(0)
    };
    let entry = entry.expect("checked");
    payout.rp = apply(entry.rp);
    payout.free_rp = apply(entry.free_rp);
    payout.wp = apply(entry.wp);
    payout.gold = apply(entry.gold);
    payout
}

fn is_counted(def: &WagerDefinition, facts: &WagerBattleFacts<'_>) -> bool {
    let Some(active) = &def.active else {
        return true;
    };
    let params = streak_params_of(&active.raw);
    if active.mode_type == "maxUnitsRankOnStartMission" {
        let min_rank = number_param(&params, "minRank").unwrap_or(0.0);
        let max_rank = number_param(&params, "maxRank");
        if facts.lineup_ranks.is_empty() {
            return false;
        }
        if let Some(max_rank) = max_rank {
            if facts
                .lineup_ranks
                .iter()
                .map(|rank| *rank as f64)
                .fold(f64::NEG_INFINITY, f64::max)
                > max_rank
            {
                return false;
            }
        }
        if !facts
            .lineup_ranks
            .iter()
            .any(|rank| *rank as f64 >= min_rank)
        {
            return false;
        }
    } else if !active.mode_type.is_empty() {
        return false;
    }
    conditions_of(active)
        .iter()
        .all(|condition| condition_holds(condition, facts))
}

fn condition_holds(condition: &StreakCondition, facts: &WagerBattleFacts<'_>) -> bool {
    let p = &condition.params;
    match condition.condition_type.as_str() {
        "online" => true,
        "eventMode" => {
            if p.get("event_name").is_some_and(|values| !values.is_empty())
                || bool_param(p, "for_clans_only") == Some(true)
            {
                return false;
            }
            if bool_param(p, "is_event") == Some(false) {
                facts.random_battle
            } else {
                !facts.random_battle
            }
        }
        "missionPostfix" => {
            let listed = p.get("postfix").is_some_and(|values| {
                values.iter().any(|value| {
                    let postfix = value.to_js_string();
                    facts.mission_name.ends_with(&postfix)
                })
            });
            if bool_param(p, "allowed") == Some(false) {
                !listed
            } else {
                listed
            }
        }
        _ => false,
    }
}

fn is_stage_won(def: &WagerDefinition, facts: &WagerBattleFacts<'_>) -> bool {
    let Some(win) = &def.win else {
        return false;
    };
    let p = streak_params_of(&win.raw);
    match win.mode_type.as_str() {
        "missionsWon" => facts.won,
        "killedPlayersScore" => {
            let kills = facts
                .events
                .iter()
                .filter(|event| {
                    kill_codes(event.fact.code)
                        && event.fact.victim_is_player
                        && !event.fact.friendly
                })
                .count() as f64;
            let mul_name = match facts.difficulty {
                EconomyDifficulty::Arcade => "mulArcade",
                EconomyDifficulty::Historical => "mulRealistic",
                EconomyDifficulty::Simulation => "mulHardcore",
            };
            let mul = number_param(&p, mul_name).unwrap_or(1.0);
            kills * mul >= number_param(&p, "num").unwrap_or(1.0)
        }
        "unlocks" => {
            let listed: Vec<String> = p
                .get("unlock")
                .map(|values| values.iter().map(StreakValue::to_js_string).collect())
                .unwrap_or_default();
            let earned = listed
                .iter()
                .filter(|id| facts.awards.get(id.as_str()).copied().unwrap_or(0) > 0)
                .count();
            !listed.is_empty()
                && earned as f64 >= number_param(&p, "num").unwrap_or(listed.len() as f64)
        }
        _ => false,
    }
}
