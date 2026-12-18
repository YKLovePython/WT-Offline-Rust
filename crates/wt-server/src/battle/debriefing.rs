//! The debriefing table of a settled battle (`stat_get_exp()` shape).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-debriefing.ts` (AGPL-3.0-or-later).

use wt_blk::{empty_block, set_param, BlkBlock, BlkValue};

use crate::battle::rewards::{empty_row_rewards, BattleRewards, RewardRow, RowRewards};
use crate::battle::rp_investment::BattleRpResult;

const STATS_RESULT_SUCCESS: i32 = 1;
const STATS_RESULT_FAIL: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockRewards {
    pub count: i64,
    pub wp: i64,
    pub exp: i64,
}

pub fn debriefing_table(
    name: &str,
    rewards: &BattleRewards,
    research: &BattleRpResult,
    unlocks: UnlockRewards,
    compensation: i64,
) -> BlkBlock {
    let mut root = empty_block(name);
    let mut root_rows: Vec<(RewardRow, RowRewards)> = Vec::new();
    for vehicle in &rewards.vehicles {
        for (row, amounts) in &vehicle.rows {
            let sum = if let Some(index) = root_rows.iter().position(|(key, _)| key == row) {
                &mut root_rows[index].1
            } else {
                root_rows.push((*row, empty_row_rewards()));
                &mut root_rows.last_mut().expect("just pushed").1
            };
            sum.count += amounts.count;
            sum.no_bonus_wp += amounts.no_bonus_wp;
            sum.no_bonus_exp += amounts.no_bonus_exp;
            sum.prem_acc_wp += amounts.prem_acc_wp;
            sum.prem_acc_exp += amounts.prem_acc_exp;
            sum.prem_mod_exp += amounts.prem_mod_exp;
            sum.booster_wp += amounts.booster_wp;
            sum.booster_exp += amounts.booster_exp;
        }
    }
    set_param(
        &mut root,
        "result",
        BlkValue::Int(if rewards.win {
            STATS_RESULT_SUCCESS
        } else {
            STATS_RESULT_FAIL
        }),
    );
    set_param(
        &mut root,
        "activity",
        BlkValue::Real(rewards.activity as f32),
    );
    set_param(
        &mut root,
        "sessionTime",
        BlkValue::Real(rewards.session_time as f32),
    );
    set_param(
        &mut root,
        "battleTime",
        BlkValue::Real(rewards.battle_time as f32),
    );
    if unlocks.count > 0 {
        root_rows.push((
            RewardRow::Unlocks,
            RowRewards {
                count: unlocks.count,
                no_bonus_wp: unlocks.wp,
                no_bonus_exp: unlocks.exp,
                ..RowRewards::default()
            },
        ));
    }
    if compensation > 0 {
        root_rows.push((
            RewardRow::ExpensesCompensation,
            RowRewards {
                count: 1,
                no_bonus_wp: compensation,
                ..RowRewards::default()
            },
        ));
    }
    write_rows(
        &mut root,
        &root_rows,
        rewards.wp_total + unlocks.wp + compensation,
        rewards.exp_total + unlocks.exp,
    );
    set_param(&mut root, "expFree", BlkValue::Int(rewards.exp_free as i32));
    let skill_bonus_total: i64 = rewards
        .vehicles
        .iter()
        .map(|vehicle| vehicle.skill_bonus_exp)
        .sum();
    set_param(
        &mut root,
        "expSkillBonusTotal",
        BlkValue::Int(skill_bonus_total as i32),
    );
    set_param(
        &mut root,
        "expSkillBonusLevel",
        BlkValue::Int(rewards.skill_bonus_level),
    );
    for branch in &research.branches {
        set_param(
            &mut root,
            format!("investUnitName{}", branch.branch_type),
            BlkValue::String(branch.unit.clone().into()),
        );
        set_param(
            &mut root,
            format!("expInvestUnit{}", branch.branch_type),
            BlkValue::Int(branch.invested as i32),
        );
        set_param(
            &mut root,
            format!("expInvestUnitTotal{}", branch.branch_type),
            BlkValue::Int(branch.total as i32),
        );
    }
    let mut aircrafts = empty_block("aircrafts");
    for vehicle in &rewards.vehicles {
        let mut block = empty_block(vehicle.vehicle.as_str());
        set_param(
            &mut block,
            "sessionTime",
            BlkValue::Real(vehicle.session_time as f32),
        );
        set_param(
            &mut block,
            "battleTime",
            BlkValue::Real(vehicle.session_time as f32),
        );
        write_rows(
            &mut block,
            &vehicle.rows,
            vehicle.wp_total,
            vehicle.exp_total,
        );
        set_param(
            &mut block,
            "expSkillBonus",
            BlkValue::Int(vehicle.skill_bonus_exp as i32),
        );
        set_param(
            &mut block,
            "expSkillBonusTotal",
            BlkValue::Int(vehicle.skill_bonus_exp as i32),
        );
        let unit = research
            .units
            .iter()
            .find(|entry| entry.unit == vehicle.vehicle);
        set_param(
            &mut block,
            "investModuleName",
            BlkValue::String(
                unit.and_then(|entry| entry.inv_module_name.clone())
                    .unwrap_or_default()
                    .into(),
            ),
        );
        set_param(
            &mut block,
            "expInvestModule",
            BlkValue::Int(unit.map(|entry| entry.inv_module_exp).unwrap_or(0) as i32),
        );
        set_param(
            &mut block,
            "expInvestModuleTotal",
            BlkValue::Int(unit.map(|entry| entry.module_total).unwrap_or(0) as i32),
        );
        set_param(
            &mut block,
            "expInvestUnit",
            BlkValue::Int(unit.map(|entry| entry.inv_unit_exp).unwrap_or(0) as i32),
        );
        set_param(
            &mut block,
            "expInvestUnitTotal",
            BlkValue::Int(unit.map(|entry| entry.unit_total).unwrap_or(0) as i32),
        );
        aircrafts.blocks.push(block);
    }
    root.blocks.push(aircrafts);
    root
}

fn write_rows(
    block: &mut BlkBlock,
    rows: &[(RewardRow, RowRewards)],
    wp_total: i64,
    exp_total: i64,
) {
    let mut total = empty_row_rewards();
    for (row, amounts) in rows {
        let name = row.as_str();
        set_param(
            block,
            format!("num{name}"),
            BlkValue::Int(amounts.count as i32),
        );
        set_param(
            block,
            format!("wp{name}"),
            BlkValue::Int((amounts.no_bonus_wp + amounts.prem_acc_wp + amounts.booster_wp) as i32),
        );
        set_param(
            block,
            format!("exp{name}"),
            BlkValue::Int(
                (amounts.no_bonus_exp
                    + amounts.prem_acc_exp
                    + amounts.prem_mod_exp
                    + amounts.booster_exp) as i32,
            ),
        );
        block.blocks.push(row_table(&format!("tbl{name}"), amounts));
        total.count += amounts.count;
        total.no_bonus_wp += amounts.no_bonus_wp;
        total.no_bonus_exp += amounts.no_bonus_exp;
        total.prem_acc_wp += amounts.prem_acc_wp;
        total.prem_acc_exp += amounts.prem_acc_exp;
        total.prem_mod_exp += amounts.prem_mod_exp;
        total.booster_wp += amounts.booster_wp;
        total.booster_exp += amounts.booster_exp;
    }
    set_param(block, "wpTotal", BlkValue::Int(wp_total as i32));
    set_param(block, "expTotal", BlkValue::Int(exp_total as i32));
    block.blocks.push(row_table("tblTotal", &total));
}

fn row_table(name: &str, amounts: &RowRewards) -> BlkBlock {
    let mut table = empty_block(name);
    set_param(
        &mut table,
        "noBonusWp",
        BlkValue::Int(amounts.no_bonus_wp as i32),
    );
    set_param(
        &mut table,
        "noBonusExp",
        BlkValue::Int(amounts.no_bonus_exp as i32),
    );
    set_param(
        &mut table,
        "premAccWp",
        BlkValue::Int(amounts.prem_acc_wp as i32),
    );
    set_param(
        &mut table,
        "premAccExp",
        BlkValue::Int(amounts.prem_acc_exp as i32),
    );
    set_param(
        &mut table,
        "premModExp",
        BlkValue::Int(amounts.prem_mod_exp as i32),
    );
    set_param(
        &mut table,
        "boosterWp",
        BlkValue::Int(amounts.booster_wp as i32),
    );
    set_param(
        &mut table,
        "boosterExp",
        BlkValue::Int(amounts.booster_exp as i32),
    );
    table
}
