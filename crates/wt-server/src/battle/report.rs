//! The battle report of `cln_wto_finish_battle` and the facts the live log records.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-report.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::{find_block, find_param, BlkBlock, BlkValue};

use crate::battle::economy::CombatEventFact;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleOutcomeKind {
    Win,
    Lose,
    Running,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BattleLife {
    pub unit: String,
    pub start: f64,
    pub end: f64,
    /// The life ended with the vehicle destroyed (not with the battle's end or a vehicle change).
    pub died: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeedKill {
    pub time: f64,
    pub killer: i32,
    pub killer_team: i32,
    pub victim: i32,
    pub victim_team: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScoreboardPlayer {
    pub id: i32,
    pub team: i32,
    pub score: i32,
    pub kills: i32,
    pub ground_kills: i32,
    pub human_kills: i32,
    pub naval_kills: i32,
    pub ai_kills: i32,
    pub ai_ground_kills: i32,
    pub ai_naval_kills: i32,
    pub assists: i32,
    pub deaths: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportedCombatEvent {
    pub time: f64,
    pub unit: String,
    pub victim: String,
    pub modifier: String,
    pub fact: CombatEventFact,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BattleReport {
    pub session_id: String,
    pub outcome: BattleOutcomeKind,
    pub local_team: i32,
    pub team_a_score: i32,
    pub team_b_score: i32,
    pub session_start: f64,
    pub session_end: f64,
    pub local_player_id: i32,
    pub lives: Vec<BattleLife>,
    pub events: Vec<ReportedCombatEvent>,
    pub feed: Vec<FeedKill>,
    pub players: Vec<ScoreboardPlayer>,
    pub nuclear_strikes: Vec<f64>,
    pub used_spares: HashMap<String, i64>,
}

fn str_of(block: &BlkBlock, name: &str) -> Option<String> {
    match find_param(block, name).map(|param| &param.value) {
        Some(BlkValue::String(value)) => value
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn int_of(block: &BlkBlock, name: &str, fallback: i32) -> i32 {
    match find_param(block, name).map(|param| &param.value) {
        Some(BlkValue::Int(value)) => *value,
        Some(BlkValue::Int64(value)) => *value as i32,
        _ => fallback,
    }
}

fn real_of(block: &BlkBlock, name: &str) -> f64 {
    match find_param(block, name).map(|param| &param.value) {
        Some(BlkValue::Real(value)) => {
            if value.is_finite() {
                f64::from(*value)
            } else {
                0.0
            }
        }
        Some(BlkValue::Int(value)) => f64::from(*value),
        _ => 0.0,
    }
}

fn bool_of(block: &BlkBlock, name: &str) -> bool {
    match find_param(block, name).map(|param| &param.value) {
        Some(BlkValue::Bool(value)) => *value,
        Some(BlkValue::Int(value)) => *value != 0,
        _ => false,
    }
}

fn is_valid_session_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `None` when the report is malformed; lives and events that make no sense are dropped.
pub fn parse_battle_report(payload: &BlkBlock) -> Option<BattleReport> {
    let session_id = str_of(payload, "sessionId")?;
    if !is_valid_session_id(&session_id) {
        return None;
    }
    let raw_outcome = str_of(payload, "outcome").unwrap_or_default();
    let session_start = real_of(payload, "sessionStart").max(0.0);
    let session_end = real_of(payload, "sessionEnd").max(session_start);
    let lives: Vec<BattleLife> = find_block(payload, "lives")
        .map(|block| {
            block
                .blocks
                .iter()
                .filter_map(|life| {
                    let unit = str_of(life, "unit")?;
                    let start = real_of(life, "start").max(session_start);
                    let end = real_of(life, "end").max(start).min(session_end);
                    Some(BattleLife {
                        unit,
                        start,
                        end,
                        died: bool_of(life, "died"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let lived_units: std::collections::HashSet<&str> =
        lives.iter().map(|life| life.unit.as_str()).collect();
    let events: Vec<ReportedCombatEvent> = find_block(payload, "events")
        .map(|block| {
            block
                .blocks
                .iter()
                .filter_map(|event| {
                    let unit = str_of(event, "unit")?;
                    if !lived_units.contains(unit.as_str()) {
                        return None;
                    }
                    Some(ReportedCombatEvent {
                        time: real_of(event, "time"),
                        unit,
                        victim: str_of(event, "victim").unwrap_or_default(),
                        modifier: str_of(event, "modifier").unwrap_or_default(),
                        fact: CombatEventFact {
                            code: int_of(event, "code", 0),
                            exp_class: str_of(event, "expClass").unwrap_or_default(),
                            victim_is_player: bool_of(event, "victimIsPlayer"),
                            friendly: bool_of(event, "friendly"),
                            damage: i64::from(int_of(event, "damage", 0).max(0)),
                        },
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut feed: Vec<FeedKill> = find_block(payload, "feed")
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|kill| FeedKill {
                    time: real_of(kill, "time"),
                    killer: int_of(kill, "killer", -1),
                    killer_team: int_of(kill, "killerTeam", 0),
                    victim: int_of(kill, "victim", -1),
                    victim_team: int_of(kill, "victimTeam", 0),
                })
                .collect()
        })
        .unwrap_or_default();
    feed.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let players: Vec<ScoreboardPlayer> = find_block(payload, "players")
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|player| ScoreboardPlayer {
                    id: int_of(player, "id", -1),
                    team: int_of(player, "team", 0),
                    score: int_of(player, "score", 0).max(0),
                    kills: int_of(player, "kills", 0).max(0),
                    ground_kills: int_of(player, "groundKills", 0).max(0),
                    human_kills: int_of(player, "humanKills", 0).max(0),
                    naval_kills: int_of(player, "navalKills", 0).max(0),
                    ai_kills: int_of(player, "aiKills", 0).max(0),
                    ai_ground_kills: int_of(player, "aiGroundKills", 0).max(0),
                    ai_naval_kills: int_of(player, "aiNavalKills", 0).max(0),
                    assists: int_of(player, "assists", 0).max(0),
                    deaths: int_of(player, "deaths", 0).max(0),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut nuclear_strikes: Vec<f64> = find_block(payload, "strikes")
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|strike| real_of(strike, "time"))
                .collect()
        })
        .unwrap_or_default();
    nuclear_strikes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut used_spares = HashMap::new();
    if let Some(spares) = find_block(payload, "spares") {
        for param in &spares.params {
            let count = match &param.value {
                BlkValue::Int(value) => i64::from(*value),
                _ => 0,
            };
            let name = param.name.to_string_lossy().into_owned();
            if !name.is_empty() && count > 0 {
                used_spares.insert(name, count);
            }
        }
    }
    Some(BattleReport {
        session_id: session_id.to_lowercase(),
        outcome: match raw_outcome.as_str() {
            "win" => BattleOutcomeKind::Win,
            "lose" => BattleOutcomeKind::Lose,
            _ => BattleOutcomeKind::Running,
        },
        local_team: int_of(payload, "localTeam", 1),
        team_a_score: int_of(payload, "teamAScore", 0),
        team_b_score: int_of(payload, "teamBScore", 0),
        session_start,
        session_end,
        local_player_id: int_of(payload, "localPlayerId", -1),
        lives,
        events,
        feed,
        players,
        nuclear_strikes,
        used_spares,
    })
}

/// The report without the support planes' lives and combat events.
pub fn without_support_planes_report(
    report: &BattleReport,
    support_planes: &std::collections::HashSet<String>,
) -> BattleReport {
    let mut copy = report.clone();
    copy.lives
        .retain(|life| !support_planes.contains(&life.unit));
    copy.events
        .retain(|event| !support_planes.contains(&event.unit));
    copy
}
