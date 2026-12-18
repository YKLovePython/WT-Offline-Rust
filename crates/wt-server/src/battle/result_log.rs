//! The `EULT_SESSION_RESULT` user log of a settled battle, plus the debriefing table.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-result-log.ts`
//! (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::{empty_block, set_param, BlkBlock, BlkParam, BlkValue};

use crate::battle::economy::DebriefingRow;
use crate::battle::repair::{AutoRepair, VehicleDamage};
use crate::battle::rewards::{BattleRewards, Bonuses, RewardRow, RowRewards};
use crate::battle::round_js;
use crate::battle::rp_investment::ResearchPointsUnit;
use crate::battle::session_store::BattleSession;
use crate::profile::{server_time_now, server_time_to_unix_seconds};
use crate::profile_rules::{append_user_log, NewUserLogEntry, EULT_SESSION_RESULT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarnedRpItem {
    pub unit: String,
    pub modification: Option<String>,
    pub rp: i64,
    pub excess_rp: i64,
}

#[derive(Debug, Clone)]
pub struct BattleResultSummary {
    pub country: String,
    pub rewards: BattleRewards,
    /// Silver Lions of the battle awards (streaks), logged separately as EULT_NEW_STREAK.
    pub unlocks_wp: i64,
    pub weapon_refill_sl: i64,
    pub used_spares: HashMap<String, i64>,
    pub rp_items: Vec<EarnedRpItem>,
    pub research_units: Vec<ResearchPointsUnit>,
    pub affected_boosters: Vec<String>,
    pub affected_wagers: Vec<String>,
    pub damages: Vec<VehicleDamage>,
    pub auto_repair: bool,
    pub repairs: Vec<AutoRepair>,
    pub compensation: i64,
    pub debriefing: BlkBlock,
}

pub fn merge_earned_rp_items(items: &[EarnedRpItem]) -> Vec<EarnedRpItem> {
    let mut merged: Vec<EarnedRpItem> = Vec::new();
    for item in items {
        if item.rp <= 0 && item.excess_rp <= 0 {
            continue;
        }
        let modification = item.modification.clone().filter(|name| !name.is_empty());
        if let Some(existing) = merged
            .iter_mut()
            .find(|entry| entry.unit == item.unit && entry.modification == modification)
        {
            existing.rp += item.rp;
            existing.excess_rp += item.excess_rp;
        } else {
            merged.push(EarnedRpItem {
                unit: item.unit.clone(),
                modification,
                rp: item.rp,
                excess_rp: item.excess_rp,
            });
        }
    }
    merged
}

fn container_of_row(row: DebriefingRow) -> Option<&'static str> {
    Some(match row {
        DebriefingRow::AirKills => "eventKill",
        DebriefingRow::GroundKills => "eventKillGround",
        DebriefingRow::NavalKills => "eventKillGround",
        DebriefingRow::HumanKills => "eventKillHuman",
        DebriefingRow::FriendlyKills => return None,
        DebriefingRow::Assist => "eventAssist",
        DebriefingRow::AirSevereDamage => "eventSevereDamage",
        DebriefingRow::ShipSevereDamage => "eventSevereDamage",
        DebriefingRow::Critical => "eventCriticalHit",
        DebriefingRow::Hit => "eventHit",
        DebriefingRow::Captures => "eventCaptureZone",
        DebriefingRow::AwardDamage => return None,
    })
}

pub fn append_battle_result_log(
    profile: &mut BlkBlock,
    session: &BattleSession,
    summary: &BattleResultSummary,
) {
    let rewards = &summary.rewards;
    let friendly_fire_penalty: i64 = rewards
        .events
        .iter()
        .filter(|settled| settled.priced.row == DebriefingRow::FriendlyKills)
        .map(|settled| settled.priced.wp)
        .sum();
    let mut body_params = vec![
        BlkParam::new("win", BlkValue::Bool(rewards.win)),
        BlkParam::new(
            "mission",
            BlkValue::String(session.mission_name.clone().into()),
        ),
    ];
    if let Some(loc_name) = session
        .mission_loc_name
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        body_params.push(BlkParam::new("locName", BlkValue::String(loc_name.into())));
    }
    body_params.extend([
        BlkParam::new("country", BlkValue::String(summary.country.clone().into())),
        BlkParam::new(
            "eventId",
            BlkValue::String(session.mode_name.clone().into()),
        ),
        BlkParam::new(
            "wpEarned",
            BlkValue::Int((rewards.wp_total + summary.unlocks_wp) as i32),
        ),
        BlkParam::new("xpEarned", BlkValue::Int(rewards.exp_total as i32)),
        BlkParam::new("activity", BlkValue::Real(rewards.activity as f32)),
        BlkParam::new("autoRepairWasOn", BlkValue::Bool(summary.auto_repair)),
    ]);
    if friendly_fire_penalty != 0 {
        body_params.push(BlkParam::new(
            "friendlyFirePenalty",
            BlkValue::Int(friendly_fire_penalty as i32),
        ));
    }
    body_params.push(BlkParam::new(
        "wtoSessionId",
        BlkValue::String(session.session_id.clone().into()),
    ));
    let mut body_blocks = vec![build_container_block(summary), summary.debriefing.clone()];
    if !summary.affected_boosters.is_empty() {
        let mut block = empty_block("affectedBoosters");
        for item_id in &summary.affected_boosters {
            block.blocks.push(item_id_block("activeBooster", item_id));
        }
        body_blocks.push(block);
    }
    let mut aircrafts = empty_block("aircrafts");
    let hp_after: HashMap<&str, f64> = summary
        .damages
        .iter()
        .map(|damage| (damage.vehicle.as_str(), damage.hp))
        .collect();
    for vehicle in &rewards.vehicles {
        set_param(
            &mut aircrafts,
            vehicle.vehicle.as_str(),
            BlkValue::Real(
                hp_after
                    .get(vehicle.vehicle.as_str())
                    .copied()
                    .unwrap_or(1.0) as f32,
            ),
        );
    }
    if !aircrafts.params.is_empty() {
        body_blocks.push(aircrafts);
    }
    if let Some(spare) = build_spare_block(&summary.used_spares) {
        body_blocks.push(spare);
    }
    if let Some(rp_earned) = build_rp_earned_block(&summary.rp_items) {
        body_blocks.push(rp_earned);
    }
    append_user_log(
        profile,
        NewUserLogEntry {
            entry_type: EULT_SESSION_RESULT,
            time_sec: server_time_to_unix_seconds(server_time_now()),
            room_id: session.room_id as i64,
            body_params,
            body_blocks,
        },
    );
}

fn build_container_block(summary: &BattleResultSummary) -> BlkBlock {
    let mut container = empty_block("container");
    let rewards = &summary.rewards;
    if summary.weapon_refill_sl > 0 {
        set_param(
            &mut container,
            "wpCostWeaponRefill",
            BlkValue::Int(summary.weapon_refill_sl as i32),
        );
    }
    let mut lists: Vec<(String, Vec<BlkBlock>)> = Vec::new();
    let push = |lists: &mut Vec<(String, Vec<BlkBlock>)>, id: &str, event: BlkBlock| {
        if let Some((_, events)) = lists.iter_mut().find(|(key, _)| key == id) {
            events.push(event);
        } else {
            lists.push((id.to_string(), vec![event]));
        }
    };
    for settled in &rewards.events {
        let Some(id) = container_of_row(settled.priced.row) else {
            continue;
        };
        let mut block = empty_block("event");
        set_param(
            &mut block,
            "offenderUnit",
            BlkValue::String(settled.event.unit.clone().into()),
        );
        if !settled.event.victim.is_empty() {
            set_param(
                &mut block,
                "victimUnit",
                BlkValue::String(settled.event.victim.clone().into()),
            );
        }
        if settled.priced.row == DebriefingRow::NavalKills
            || settled.priced.row == DebriefingRow::ShipSevereDamage
        {
            set_param(&mut block, "victimUnitFileName", text("ships/"));
        }
        write_amounts(
            &mut block,
            settled.priced.wp,
            settled.priced.exp,
            &settled.bonuses,
        );
        push(&mut lists, id, block);
    }
    let mut mission_wp = 0i64;
    for vehicle in &rewards.vehicles {
        if vehicle.session_time > 0.0 {
            let mut block = empty_block("event");
            set_param(
                &mut block,
                "unit",
                BlkValue::String(vehicle.vehicle.clone().into()),
            );
            set_param(
                &mut block,
                "lifetime",
                BlkValue::Int(round_js(vehicle.session_time) as i32),
            );
            write_amounts(&mut block, 0, 0, &Bonuses::default());
            push(&mut lists, "unitSessionAward", block);
        }
        if let Some(time) = vehicle.row(RewardRow::BattleTime) {
            let mut block = empty_block("event");
            set_param(
                &mut block,
                "offenderUnit",
                BlkValue::String(vehicle.vehicle.clone().into()),
            );
            write_amounts(
                &mut block,
                time.no_bonus_wp,
                time.no_bonus_exp,
                &bonuses_from_row(time),
            );
            push(&mut lists, "eventBattletime", block);
        }
        if let Some(timed) = vehicle.row(RewardRow::TimedAward) {
            let mut block = empty_block("event");
            set_param(
                &mut block,
                "offenderUnit",
                BlkValue::String(vehicle.vehicle.clone().into()),
            );
            write_amounts(&mut block, timed.no_bonus_wp, 0, &bonuses_from_row(timed));
            push(&mut lists, "eventTimedAward", block);
        }
        if let Some(mission) = vehicle.row(RewardRow::Mission) {
            mission_wp += mission.no_bonus_wp + mission.prem_acc_wp + mission.booster_wp;
        }
    }
    for (id, events) in lists {
        let mut block = BlkBlock::new(id.as_str());
        block.blocks = events;
        container.blocks.push(block);
    }
    if mission_wp > 0 {
        set_param(
            &mut container,
            "wpMissionEndAward",
            BlkValue::Int(mission_wp as i32),
        );
    }
    let skill_units: Vec<BlkBlock> = rewards
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.skill_bonus_exp > 0)
        .map(|vehicle| {
            let mut unit = empty_block("unit");
            set_param(
                &mut unit,
                "unit",
                BlkValue::String(vehicle.vehicle.clone().into()),
            );
            set_param(
                &mut unit,
                "bonusLevel",
                BlkValue::Int(rewards.skill_bonus_level),
            );
            set_param(
                &mut unit,
                "exp",
                BlkValue::Int(vehicle.skill_bonus_exp as i32),
            );
            unit
        })
        .collect();
    if !skill_units.is_empty() {
        let mut block = BlkBlock::new("expSkillBonus");
        block.blocks = skill_units;
        container.blocks.push(block);
    }
    if !summary.research_units.is_empty() {
        let mut block = BlkBlock::new("researchPoints");
        block.blocks = summary
            .research_units
            .iter()
            .map(research_points_unit_block)
            .collect();
        container.blocks.push(block);
    }
    if !summary.repairs.is_empty() {
        let mut repaired = empty_block("aircraftsRepaired");
        for (index, repair) in summary.repairs.iter().enumerate() {
            set_param(
                &mut repaired,
                format!("aname{index}"),
                BlkValue::String(repair.vehicle.clone().into()),
            );
            set_param(
                &mut repaired,
                format!("cost{index}"),
                BlkValue::Int(repair.cost as i32),
            );
        }
        container.blocks.push(repaired);
    }
    if summary.compensation > 0 {
        set_param(
            &mut container,
            "wpExpensesCompensation",
            BlkValue::Int(summary.compensation as i32),
        );
    }
    if !summary.affected_wagers.is_empty() {
        let mut wagers = empty_block("affectedWagers");
        for item_id in &summary.affected_wagers {
            wagers.params.push(BlkParam::new(
                "itemId",
                BlkValue::String(item_id.clone().into()),
            ));
        }
        container.blocks.push(wagers);
    }
    container
}

fn text(value: &str) -> BlkValue {
    BlkValue::String(value.into())
}

fn item_id_block(name: &str, item_id: &str) -> BlkBlock {
    let mut block = empty_block(name);
    set_param(&mut block, "itemId", text(item_id));
    block
}

fn set_int(block: &mut BlkBlock, name: &str, value: i64) {
    set_param(block, name, BlkValue::Int(value as i32));
}

fn set_string(block: &mut BlkBlock, name: &str, value: &str) {
    set_param(block, name, text(value));
}

fn research_points_unit_block(unit: &ResearchPointsUnit) -> BlkBlock {
    let mut block = empty_block("unit");
    set_string(&mut block, "unit", &unit.unit);
    set_int(&mut block, "noBonusExpTotal", unit.no_bonus_exp_total);
    set_int(&mut block, "premAccExpTotal", unit.prem_acc_exp_total);
    set_int(&mut block, "premModExpTotal", unit.prem_mod_exp_total);
    set_int(&mut block, "boosterExpTotal", unit.booster_exp_total);
    set_int(&mut block, "expSkillBonus", unit.exp_skill_bonus);
    if let Some(name) = unit
        .inv_module_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        set_string(&mut block, "invModuleName", name);
    }
    set_int(&mut block, "invModuleExp", unit.inv_module_exp);
    if unit.new_nation_bonus_exp > 0 {
        set_int(
            &mut block,
            "newNationBonusPercent",
            round_js(unit.new_nation_bonus_percent),
        );
        set_int(&mut block, "newNationBonusExp", unit.new_nation_bonus_exp);
    }
    if unit.child_bonus_exp > 0 {
        set_int(
            &mut block,
            "childBonusPercent",
            round_js(unit.child_bonus_percent),
        );
        set_int(&mut block, "childBonusExp", unit.child_bonus_exp);
    }
    if unit.rank_diff_penalty_exp > 0 {
        set_int(
            &mut block,
            "rankDiffPenaltyPercent",
            round_js(unit.rank_diff_penalty_percent),
        );
        set_int(&mut block, "rankDiffPenaltyExp", unit.rank_diff_penalty_exp);
    }
    if let Some(name) = unit
        .inv_unit_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        set_string(&mut block, "invUnitName", name);
    }
    set_int(&mut block, "invUnitExp", unit.inv_unit_exp);
    block
}

fn write_amounts(block: &mut BlkBlock, wp: i64, exp: i64, bonuses: &Bonuses) {
    set_int(block, "wpNoBonus", wp);
    set_int(block, "expNoBonus", exp);
    if bonuses.prem_acc_wp != 0 {
        set_int(block, "wpPremAcc", bonuses.prem_acc_wp);
    }
    if bonuses.prem_acc_exp != 0 {
        set_int(block, "expPremAcc", bonuses.prem_acc_exp);
    }
    if bonuses.prem_mod_exp != 0 {
        set_int(block, "expPremMod", bonuses.prem_mod_exp);
    }
    if bonuses.booster_wp != 0 {
        set_int(block, "wpBooster", bonuses.booster_wp);
    }
    if bonuses.booster_exp != 0 {
        set_int(block, "expBooster", bonuses.booster_exp);
    }
}

fn bonuses_from_row(row: &RowRewards) -> Bonuses {
    Bonuses {
        prem_acc_wp: row.prem_acc_wp,
        prem_acc_exp: row.prem_acc_exp,
        prem_mod_exp: row.prem_mod_exp,
        booster_wp: row.booster_wp,
        booster_exp: row.booster_exp,
    }
}

fn build_spare_block(used_spares: &HashMap<String, i64>) -> Option<BlkBlock> {
    let entries: Vec<(&String, &i64)> = used_spares
        .iter()
        .filter(|(unit, count)| !unit.is_empty() && **count > 0)
        .collect();
    if entries.is_empty() {
        return None;
    }
    let mut block = empty_block("spare");
    for (unit, count) in entries {
        set_param(&mut block, unit.as_str(), BlkValue::Int(*count as i32));
    }
    Some(block)
}

fn build_rp_earned_block(items: &[EarnedRpItem]) -> Option<BlkBlock> {
    if items.is_empty() {
        return None;
    }
    let mut block = empty_block("rpEarned");
    for (index, item) in items.iter().enumerate() {
        set_string(&mut block, &format!("aname{index}"), &item.unit);
        if let Some(modification) = item.modification.as_deref().filter(|name| !name.is_empty()) {
            set_string(&mut block, &format!("mname{index}"), modification);
        }
        set_int(&mut block, &format!("mrp{index}"), item.rp);
        if item.excess_rp > 0 {
            set_int(&mut block, &format!("merp{index}"), item.excess_rp);
        }
    }
    Some(block)
}
