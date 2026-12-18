//! The `mrpc.generic_notify` message that starts a local battle (`from: "wto_battle"`,
//! `func: "launch"`).
//!
//! Ported from WT-Offline `apps/server/src/matching/battle-launch-notify.ts`
//! (AGPL-3.0-or-later).

use serde_json::{json, Map, Value};
use wt_blk::{BlkBlock, BlkValue};

use crate::battle::extra_slots::ExtraBattleSlot;
use crate::battle::matchmaker::BattleLaunchPlan;
use crate::battle::mission_settings::battle_mission_settings;
use crate::battle::spawn_score::BattleSpawnScore;
use crate::game_modes::SINGLE_SPAWN;

fn wire_value(name: &str, value: &BlkValue) -> Result<Value, String> {
    match value {
        BlkValue::String(value) => Ok(json!(["t", value.as_str().unwrap_or("")])),
        BlkValue::Int(value) => Ok(json!(["i", value])),
        BlkValue::Real(value) => Ok(json!(["r", crate::battle::js_number(f64::from(*value))])),
        BlkValue::Bool(value) => Ok(json!(["b", value])),
        other => Err(format!(
            "mission settings parameter {name} has type {}, which the launch message cannot carry",
            other.type_name()
        )),
    }
}

fn to_wire(block: &BlkBlock) -> Result<Value, String> {
    let mut params = Vec::new();
    for param in &block.params {
        let name = param.name.to_string_lossy().into_owned();
        let mut entry = vec![Value::String(name.clone())];
        let wire = wire_value(&name, &param.value)?;
        if let Value::Array(parts) = wire {
            entry.extend(parts);
        }
        params.push(Value::Array(entry));
    }
    let mut blocks = Vec::new();
    for child in &block.blocks {
        blocks.push(json!([child.name.to_string_lossy(), to_wire(child)?]));
    }
    Ok(json!({ "p": params, "b": blocks }))
}

pub fn serialize_selected_slot(slot: &crate::battle::matchmaker::BattleCrewSlot) -> Value {
    json!({ "idInCountry": slot.id_in_country, "unitName": slot.unit_name })
}

pub fn serialize_extra_slot(slot: &ExtraBattleSlot) -> Value {
    let mut object = Map::new();
    object.insert("unitName".to_string(), json!(slot.unit_name));
    if let Some(cost) = slot.persistent_cost {
        object.insert("persistentCost".to_string(), json!(cost));
    }
    object.insert(
        "allModifications".to_string(),
        json!(slot.all_modifications),
    );
    object.insert("modifications".to_string(), json!(slot.modifications));
    if let Some(weapon) = &slot.force_weapon {
        object.insert("forceWeapon".to_string(), json!(weapon));
    }
    if let Some(group) = &slot.group_name {
        object.insert("groupName".to_string(), json!(group));
    }
    Value::Object(object)
}

pub fn serialize_spawn_score(score: &BattleSpawnScore) -> Value {
    let costs: Map<String, Value> = score
        .unit_costs
        .iter()
        .map(|(unit, cost)| (unit.clone(), json!(cost)))
        .collect();
    json!({ "maxScore": score.max_score, "unitCosts": costs })
}

fn with_country_prefix(country: &str) -> String {
    if country.starts_with("country_") {
        country.to_string()
    } else {
        format!("country_{country}")
    }
}

pub fn battle_launch_notify(
    plan: &BattleLaunchPlan,
    awards: Value,
    scores: &[(String, f64)],
) -> Result<Value, String> {
    let mission = to_wire(&battle_mission_settings(plan, scores))?;
    let mut mission_lobby = Map::new();
    mission_lobby.insert("name".to_string(), json!(plan.mission_name));
    mission_lobby.insert("difficulty".to_string(), json!(plan.difficulty));
    if plan.selected_slot.is_some() {
        mission_lobby.insert("maxRespawns".to_string(), json!(SINGLE_SPAWN));
    }
    let lobby = json!({
        "game_mode_id": plan.mode_id,
        "game_mode_name": plan.mode_name,
        "economicName": plan.economic_name,
        "symmetricTeams": plan.symmetric_teams,
        "country_allies": plan.countries_allies.iter().map(|c| with_country_prefix(c)).collect::<Vec<_>>(),
        "country_axis": plan.countries_axis.iter().map(|c| with_country_prefix(c)).collect::<Vec<_>>(),
        "mission": Value::Object(mission_lobby),
    });
    let mut battle = Map::new();
    battle.insert("sessionId".to_string(), json!(plan.session_id));
    battle.insert("modeName".to_string(), json!(plan.mode_name));
    battle.insert("economicName".to_string(), json!(plan.economic_name));
    battle.insert("country".to_string(), json!(plan.country));
    battle.insert("missionName".to_string(), json!(plan.mission_name));
    if let Some(slot) = &plan.selected_slot {
        battle.insert("selectedSlot".to_string(), serialize_selected_slot(slot));
    }
    battle.insert(
        "extraBattleSlots".to_string(),
        Value::Array(
            plan.extra_battle_slots
                .iter()
                .map(serialize_extra_slot)
                .collect(),
        ),
    );
    if let Some(score) = &plan.spawn_score {
        battle.insert("spawnScore".to_string(), serialize_spawn_score(score));
    }
    battle.insert("awards".to_string(), awards);
    Ok(json!({
        "from": "wto_battle",
        "func": "launch",
        "mission": mission,
        "lobby": lobby,
        "battle": Value::Object(battle),
    }))
}
