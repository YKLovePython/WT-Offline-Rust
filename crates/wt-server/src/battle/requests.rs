//! Matching-request helpers for the battle flow: `wtmm_static.calc_ranks`, queue mode
//! resolution and player entry parsing, and the `wto_battle.fact` live handler.
//!
//! Ported from WT-Offline `apps/server/src/matching/battle-queue-requests.ts` and
//! `battle-live-requests.ts` (AGPL-3.0-or-later).

use serde_json::{json, Map, Value};

use crate::battle::extra_slots::MAX_BATTLE_CREW_SLOTS;
use crate::battle::live_log::LiveBattleLog;
use crate::battle::ranks::{
    max_mode_mrank, unit_class_of_exp_class, unit_class_of_type_code, CraftRankEntry,
};
use crate::battle::report::{BattleLife, FeedKill, ReportedCombatEvent};
use crate::battle::streaks::StreakFacts;
use crate::battle::BattleData;
use crate::game_modes::{GameModes, OfferedGameMode};

pub struct PlayerEntry {
    pub country: String,
    pub selected_slot: Option<i32>,
    pub banned_missions: std::collections::HashSet<String>,
    pub disliked_missions: std::collections::HashSet<String>,
}

fn json_number_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && value.fract() == 0.0)
                .map(|value| value as i64)
        }),
        _ => None,
    }
}

fn json_number_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        _ => None,
    }
}

fn parse_player_crafts(raw: Option<&Value>) -> Vec<CraftRankEntry> {
    let Some(Value::Array(crafts)) = raw else {
        return Vec::new();
    };
    crafts
        .iter()
        .filter_map(|craft| {
            let object = craft.as_object()?;
            let mrank = object
                .get("mrank")
                .and_then(json_number_f64)
                .filter(|value| value.is_finite())?;
            let from_exp = object
                .get("craftType")
                .and_then(Value::as_str)
                .and_then(unit_class_of_exp_class);
            let from_code = object
                .get("unitTypeCode")
                .and_then(json_number_i64)
                .and_then(unit_class_of_type_code);
            Some(CraftRankEntry {
                unit_class: from_exp.or(from_code),
                mrank: mrank.trunc().max(0.0) as i32,
            })
        })
        .collect()
}

pub fn calc_ranks_answer(params: &Value, game_modes: Option<&GameModes>) -> Value {
    let mode = params
        .get("gameModeId")
        .and_then(json_number_i64)
        .and_then(|id| u32::try_from(id).ok())
        .and_then(|id| game_modes.and_then(|modes| modes.by_id(id)));
    let players = params
        .get("players")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut answer = Map::new();
    for raw_player in &players {
        let Some(object) = raw_player.as_object() else {
            continue;
        };
        let Some(name) = object.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let crafts = parse_player_crafts(object.get("crafts"));
        let slot = object
            .get("slot")
            .and_then(json_number_i64)
            .filter(|_| {
                object
                    .get("slot")
                    .and_then(json_number_f64)
                    .is_some_and(|value| value.fract() == 0.0)
            })
            .unwrap_or(-1);
        let scoped_crafts: Vec<CraftRankEntry> = if let Some(mode) = mode {
            if mode.declaration.multi_slot == Some(false)
                && slot >= 0
                && (slot as usize) < crafts.len()
            {
                let single = crafts[slot as usize];
                if single.unit_class == Some(mode.declaration.required_class) {
                    vec![single]
                } else {
                    crafts
                }
            } else {
                crafts
            }
        } else {
            crafts
        };
        let mrank = if let Some(mode) = mode {
            max_mode_mrank(
                &scoped_crafts,
                mode.declaration.required_class,
                mode.declaration.allowed_classes,
            )
        } else {
            scoped_crafts
                .iter()
                .map(|craft| craft.mrank)
                .max()
                .unwrap_or(0)
        };
        answer.insert(name.to_string(), json!([{ "mrank": mrank }]));
    }
    Value::Object(answer)
}

pub fn resolve_queued_modes<'a>(
    params: &Value,
    game_modes: &'a GameModes,
) -> Vec<&'a OfferedGameMode> {
    if let Some(id) = params.get("game_mode_id").and_then(json_number_i64) {
        return u32::try_from(id)
            .ok()
            .and_then(|id| game_modes.by_id(id))
            .into_iter()
            .collect();
    }
    if let Some(Value::Array(ids)) = params.get("game_modes_list") {
        return ids
            .iter()
            .filter_map(json_number_i64)
            .filter_map(|id| u32::try_from(id).ok())
            .filter_map(|id| game_modes.by_id(id))
            .collect();
    }
    if let Some(mode_name) = params
        .get("mode")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
    {
        let Some(primary) = game_modes.by_name(mode_name) else {
            return Vec::new();
        };
        let family = game_modes.by_economic_name(primary.declaration.economic_name);
        if family.is_empty() {
            return vec![primary];
        }
        return family;
    }
    Vec::new()
}

fn to_string_set(raw: Option<&Value>) -> std::collections::HashSet<String> {
    match raw {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect(),
        _ => std::collections::HashSet::new(),
    }
}

pub fn extract_player_entry(params: &Value, user_id: &str) -> Option<PlayerEntry> {
    let players = params.get("players").and_then(Value::as_object)?;
    let entry = players.get(user_id).and_then(Value::as_object)?;
    let raw_country = entry
        .get("country")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if raw_country.is_empty() {
        return None;
    }
    let country = if raw_country.starts_with("country_") {
        raw_country.to_string()
    } else {
        format!("country_{raw_country}")
    };
    let selected_slot = entry
        .get("slots")
        .and_then(Value::as_object)
        .and_then(|slots| slots.get(&country).or_else(|| slots.get(raw_country)))
        .and_then(json_number_i64)
        .filter(|slot| *slot >= 0 && *slot < MAX_BATTLE_CREW_SLOTS as i64)
        .map(|slot| slot as i32);
    Some(PlayerEntry {
        country,
        selected_slot,
        banned_missions: to_string_set(entry.get("bannedMissions")),
        disliked_missions: to_string_set(entry.get("dislikedMissions")),
    })
}

// ---------------------------------------------------------------------------------------
// Live facts (`wto_battle.fact`)
// ---------------------------------------------------------------------------------------

fn str_value(p: &Value, name: &str) -> String {
    p.get(name)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn num_value(p: &Value, name: &str) -> f64 {
    p.get(name).and_then(json_number_f64).unwrap_or(0.0)
}

fn int_value(p: &Value, name: &str, fallback: i32) -> i32 {
    p.get(name)
        .and_then(json_number_f64)
        .map(|value| value.trunc() as i32)
        .unwrap_or(fallback)
}

fn record_fact(log: &mut LiveBattleLog, p: &Value) -> bool {
    match p.get("kind").and_then(Value::as_str).unwrap_or("") {
        "event" => {
            log.events.push(ReportedCombatEvent {
                time: num_value(p, "time"),
                unit: str_value(p, "unit"),
                victim: str_value(p, "victim"),
                modifier: str_value(p, "modifier"),
                fact: crate::battle::economy::CombatEventFact {
                    code: int_value(p, "code", -1),
                    exp_class: str_value(p, "expClass"),
                    victim_is_player: p.get("victimIsPlayer").and_then(Value::as_bool)
                        == Some(true),
                    friendly: p.get("friendly").and_then(Value::as_bool) == Some(true),
                    damage: i64::from(int_value(p, "damage", 0)),
                },
            });
            true
        }
        "life" => {
            log.lives.push(BattleLife {
                unit: str_value(p, "unit"),
                start: num_value(p, "start"),
                end: num_value(p, "end"),
                died: p.get("died").and_then(Value::as_bool) == Some(true),
            });
            true
        }
        "kill" => {
            log.feed.push(FeedKill {
                time: num_value(p, "time"),
                killer: int_value(p, "killer", -1),
                killer_team: int_value(p, "killerTeam", 0),
                victim: int_value(p, "victim", -1),
                victim_team: int_value(p, "victimTeam", 0),
            });
            true
        }
        "strike" => {
            log.nuclear_strikes.push(num_value(p, "time"));
            true
        }
        _ => false,
    }
}

pub fn live_fact(
    params: &Value,
    user_id: &str,
    battle: &crate::battle::BattleState,
    data: &BattleData,
) -> Value {
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_lowercase)
        .unwrap_or_default();
    let Some(session) = battle.sessions.find_for_user(&session_id, user_id) else {
        return json!({ "streaks": [] });
    };
    if session.settled {
        return json!({ "streaks": [] });
    }
    battle.live_logs.with_log(&session.session_id, |log| {
        if !record_fact(log, params) {
            return json!({ "streaks": [] });
        }
        let lives: Vec<BattleLife> = log
            .lives
            .iter()
            .filter(|life| !data.support_planes.contains(&life.unit))
            .cloned()
            .collect();
        let events: Vec<ReportedCombatEvent> = log
            .events
            .iter()
            .filter(|event| !data.support_planes.contains(&event.unit))
            .cloned()
            .collect();
        let mut session_end = 0.0f64;
        for life in &log.lives {
            session_end = session_end.max(life.end);
        }
        for event in &log.events {
            session_end = session_end.max(event.time);
        }
        for strike in &log.nuclear_strikes {
            session_end = session_end.max(*strike);
        }
        let facts = StreakFacts {
            events,
            lives,
            feed: log.feed.clone(),
            nuclear_strikes: log.nuclear_strikes.clone(),
            local_player_id: int_value(params, "localPlayerId", -1),
            local_team: int_value(params, "localTeam", 0),
            players: None,
            outcome: None,
            session_end,
        };
        let awarded = data.streaks.evaluate(&facts, &session, &data.economy);
        let fresh: Vec<_> = awarded
            .into_iter()
            .filter(|streak| !streak.hidden && !log.announced.contains(&streak.key))
            .collect();
        for streak in &fresh {
            log.announced.insert(streak.key.clone());
        }
        json!({
            "streaks": fresh.iter().map(|streak| json!({
                "id": streak.id,
                "stage": streak.stage.unwrap_or(-1),
                "stageParam": crate::battle::js_number(streak.stage_param),
                "wp": streak.wp,
                "exp": streak.exp,
            })).collect::<Vec<_>>()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calc_ranks_uses_aircraft_class_and_highest_rank() {
        let params = json!({
            "players": [{
                "name": "Player",
                "crafts": [
                    { "craftType": "exp_fighter", "mrank": 12.9 },
                    { "craftType": "exp_bomber", "mrank": 18.2 },
                    { "unitTypeCode": 1, "mrank": 5.0 }
                ]
            }]
        });
        let answer = calc_ranks_answer(&params, None);
        assert_eq!(answer["Player"][0]["mrank"], 18);
        let params = json!({
            "players": [{
                "name": "Empty",
                "crafts": [{ "craftType": "exp_tank", "mrank": 9 }]
            }]
        });
        let answer = calc_ranks_answer(&params, None);
        assert_eq!(answer["Empty"][0]["mrank"], 9);
    }
}
