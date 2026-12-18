//! Mission settings for a local battle: the block the client hands to the native
//! `select_training_mission` (guiMission) to host the battle as an in-process LocalMP session.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-mission-settings.ts` (AGPL-3.0-or-later).

use wt_blk::{append_param, empty_block, ensure_block, set_param, BlkBlock, BlkValue};

use crate::battle::matchmaker::BattleLaunchPlan;
use crate::battle::ranks::BotPoolEntry;
use crate::game_modes::SINGLE_SPAWN;

const LOCALIZATION_KEYS: &[&str] = &[
    "locName",
    "locDesc",
    "locNameTeamA",
    "locNameTeamB",
    "locDescTeamA",
    "locDescTeamB",
    "loc_name",
    "postfix",
    "restoreType",
];

const RULE_KEYS: &[&str] = &[
    "scoreLimit",
    "timeLimit",
    "killLimit",
    "deathPenaltyMul",
    "ctaCaptureZoneEqualPenaltyMul",
    "ctaCaptureZonePenaltyMul",
    "captureZonePenaltyMul",
    "scorePerSec",
    "ctaInstantDecreaseTicketsWhenNoRespawn",
    "randomSpawnTeams",
    "remapAiTankModels",
    "useAlternativeMapCoord",
];

const VERSUS_SWITCHES: &[&str] = &[
    "gt_versus",
    "gt_mp_tickets",
    "gt_mp_capture",
    "gt_use_wp",
    "gt_use_xp",
    "gt_use_stats",
    "gt_use_unlocks",
    "isLimitedAmmo",
    "allowUseArtillerySupport",
    "isBotsAllowed",
    "autoBalance",
];

fn text(value: &str) -> BlkValue {
    BlkValue::String(value.into())
}

fn integer(value: i32) -> BlkValue {
    BlkValue::Int(value)
}

fn flag(value: bool) -> BlkValue {
    BlkValue::Bool(value)
}

fn real(value: f64) -> BlkValue {
    BlkValue::Real(value as f32)
}

pub fn battle_mission_settings(plan: &BattleLaunchPlan, scores: &[(String, f64)]) -> BlkBlock {
    let mut settings = empty_block("");
    copy_mission_params(&mut settings, plan);
    if let Some(level) = &plan.level {
        set_param(&mut settings, "level", text(level));
    }
    if let Some(environment) = &plan.environment {
        set_param(&mut settings, "environment", text(environment));
    }
    if let Some(weather) = &plan.weather {
        set_param(&mut settings, "weather", text(weather));
    }
    set_param(&mut settings, "localMP", flag(true));
    set_param(&mut settings, "name", text(&plan.mission_name));
    set_param(&mut settings, "economicName", text(&plan.economic_name));
    set_param(&mut settings, "gameModeName", text(&plan.mode_name));
    set_param(&mut settings, "mis_file", text(&plan.mission_file));
    set_param(&mut settings, "chapter", text("skirmish"));
    set_param(&mut settings, "type", text(&plan.mission_type));
    set_param(&mut settings, "difficulty", text(&plan.difficulty));
    set_param(&mut settings, "country_allies", text(&plan.country_allies));
    set_param(&mut settings, "country_axis", text(&plan.country_axis));
    set_param(&mut settings, "arcadeCountry", flag(true));
    set_param(&mut settings, "symmetricTeams", flag(plan.symmetric_teams));
    set_param(&mut settings, "gt_mp_solo", flag(false));
    for name in VERSUS_SWITCHES {
        set_param(&mut settings, *name, flag(true));
    }
    set_param(
        &mut settings,
        "allowSpare",
        flag(plan.selected_slot.is_none()),
    );
    if plan.selected_slot.is_some() {
        set_param(&mut settings, "maxRespawns", integer(SINGLE_SPAWN));
        set_param(
            &mut settings,
            "ctaInstantDecreaseTicketsWhenNoRespawn",
            flag(true),
        );
        set_param(
            &mut settings,
            "numBotRespawns",
            integer(plan.air_bot_respawns),
        );
    }
    set_param(&mut settings, "useSpawnScore", flag(plan.use_spawn_score));
    set_param(&mut settings, "useTankBots", flag(plan.use_tank_bots));
    set_param(&mut settings, "useShipBots", flag(plan.use_ship_bots));
    set_param(&mut settings, "maxPlayers", integer(plan.max_players));
    set_param(&mut settings, "maxBots", integer(plan.max_bots));

    add_persistent_spawn_costs(&mut settings, plan);
    {
        let score_params = ensure_block(&mut settings, "customScoreParams");
        for (name, value) in scores {
            set_param(score_params, name.as_str(), real(*value));
        }
    }
    for name in ["ranks", "forcedRanks"] {
        let ranks = ensure_block(&mut settings, name);
        set_param(ranks, "min", integer(plan.min_mrank));
        set_param(ranks, "max", integer(plan.max_mrank));
    }
    let custom_rules = ensure_block(&mut settings, "customRules");
    custom_rules.blocks.push(custom_bots_block(plan));
    settings
}

fn copy_mission_params(settings: &mut BlkBlock, plan: &BattleLaunchPlan) {
    let wanted_localization: std::collections::HashSet<&str> =
        LOCALIZATION_KEYS.iter().copied().collect();
    let wanted_rules: std::collections::HashSet<&str> = RULE_KEYS.iter().copied().collect();
    let mut all_wanted = wanted_localization.clone();
    all_wanted.extend(wanted_rules.iter().copied());
    for param in &plan.mission.mission_params {
        let name = param.name.to_string_lossy();
        if all_wanted.contains(name.as_ref()) {
            set_param(settings, param.name.clone(), param.value.clone());
        }
    }
    if let Some(params) = plan.mission.difficulty_params.get(&plan.difficulty) {
        for param in params {
            let name = param.name.to_string_lossy();
            if wanted_rules.contains(name.as_ref()) {
                set_param(settings, param.name.clone(), param.value.clone());
            }
        }
    }
}

fn add_persistent_spawn_costs(settings: &mut BlkBlock, plan: &BattleLaunchPlan) {
    let costed: Vec<(&str, i32)> = plan
        .extra_battle_slots
        .iter()
        .filter_map(|slot| {
            let cost = slot.persistent_cost?;
            (cost > 0 && !slot.unit_name.is_empty()).then_some((slot.unit_name.as_str(), cost))
        })
        .collect();
    if costed.is_empty() {
        return;
    }
    let custom = ensure_block(settings, "customSpawnScore");
    let costs = ensure_block(custom, "persistent_costs");
    for (unit, cost) in costed {
        set_param(costs, unit, integer(cost));
    }
}

fn custom_bots_block(plan: &BattleLaunchPlan) -> BlkBlock {
    let mut bots = empty_block("customBots");
    set_param(
        &mut bots,
        "wtoPlayerTeam",
        text(&plan.player_team.to_string()),
    );
    set_param(
        &mut bots,
        "wtoTeamACountries",
        text(&plan.countries_allies.join(";")),
    );
    set_param(
        &mut bots,
        "wtoTeamBCountries",
        text(&plan.countries_axis.join(";")),
    );
    set_param(
        &mut bots,
        "numBotRespawnsInMultiSlot",
        integer(plan.air_bot_respawns),
    );
    set_param(
        &mut bots,
        "numTankBotRespawnsInMultiSlot",
        integer(plan.tank_bot_respawns),
    );
    set_param(
        &mut bots,
        "numBotRespawnsInVersus",
        integer(plan.air_bot_respawns),
    );
    set_param(
        &mut bots,
        "numTankBotRespawnsInVersus",
        integer(plan.tank_bot_respawns),
    );
    bots.blocks
        .push(pool_block("allowedTanks", "tank", &plan.custom_bots.tanks));
    bots.blocks.push(pool_block(
        "allowedAircrafts",
        "aircraft",
        &plan.custom_bots.aircrafts,
    ));
    bots.blocks
        .push(pool_block("allowedShips", "ship", &plan.custom_bots.ships));
    bots
}

fn pool_block(name: &str, entry_name: &str, entries: &[BotPoolEntry]) -> BlkBlock {
    let mut pool = empty_block(name);
    for entry in entries {
        let mut block = empty_block(entry_name);
        append_param(&mut block, "name", text(&entry.name));
        append_param(&mut block, "weight", real(entry.weight));
        append_param(&mut block, "country", text(&entry.country));
        if let Some(loadout) = &entry.aircraft_loadout {
            let preset = ensure_block(&mut block, "preset");
            set_param(preset, "name", text(&loadout.preset));
            for modification in &loadout.modifications {
                append_param(&mut block, "addModification", text(modification));
            }
        }
        pool.blocks.push(block);
    }
    pool
}
