//! The player's boosters and wager in a battle's settlement.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-items.ts` (AGPL-3.0-or-later).

use wt_blk::{BlkBlock, BlkParam, BlkValue};

use crate::battle::boosters::ActiveBooster;
use crate::battle::wager::{WagerBattleOutcome, WagerState};
use crate::items::{ItemCatalogue, WagerDefinition};
use crate::profile::{int_field, set_int, set_int64};
use crate::profile_rules::{
    active_uids, add_free_research_points, add_golden_eagles, add_silver_lions, append_user_log,
    item_record, item_record_mut, owned_item, remove_item, NewUserLogEntry, EULT_CHARD_AWARD,
    EULT_REMOVE_ITEM,
};

#[derive(Debug, Clone, Copy)]
pub struct LogTarget {
    pub time_sec: i64,
    pub room_id: i64,
}

pub fn active_battle_boosters(profile: &BlkBlock, catalogue: &ItemCatalogue) -> Vec<ActiveBooster> {
    active_uids(profile, "itemActiveBoosters")
        .into_iter()
        .filter_map(|uid| {
            let owned = owned_item(profile, &uid)?;
            let booster = catalogue.item(&owned.id)?.booster.clone()?;
            let record = item_record(profile, &uid)?;
            Some(ActiveBooster {
                uid,
                id: owned.id,
                booster,
                progress: int_field(record, "progress").unwrap_or(0),
            })
        })
        .collect()
}

pub fn record_booster_uses(
    profile: &mut BlkBlock,
    uses: &[crate::battle::boosters::BoosterUse],
    log: LogTarget,
) {
    for item in uses {
        if item.finished {
            remove_item(profile, &item.booster.uid);
            append_user_log(
                profile,
                NewUserLogEntry {
                    entry_type: EULT_REMOVE_ITEM,
                    time_sec: log.time_sec,
                    room_id: log.room_id,
                    body_params: vec![
                        string_param("id", &item.booster.id),
                        string_param("uid", &item.booster.uid),
                        string_param("itemType", "rateBooster"),
                        string_param("reason", "consumed"),
                    ],
                    body_blocks: Vec::new(),
                },
            );
        } else if let Some(record) = item_record_mut(profile, &item.booster.uid) {
            set_int(record, "progress", item.progress as i32);
        }
    }
}

#[derive(Debug, Clone)]
pub struct ActiveWager {
    pub uid: String,
    pub id: String,
    pub wager: WagerDefinition,
    pub state: WagerState,
}

pub fn active_wager(profile: &BlkBlock, catalogue: &ItemCatalogue) -> Option<ActiveWager> {
    let uid = active_uids(profile, "itemActiveWagers")
        .into_iter()
        .next()?;
    if uid.is_empty() {
        return None;
    }
    let owned = owned_item(profile, &uid)?;
    let wager = catalogue.item(&owned.id)?.wager.clone()?;
    let record = item_record(profile, &uid)?;
    Some(ActiveWager {
        uid: uid.clone(),
        id: owned.id,
        wager,
        state: WagerState {
            stake: int_field(record, "wager").unwrap_or(0),
            num_wins: int_field(record, "numWins").unwrap_or(0),
            num_battles: int_field(record, "numBattles").unwrap_or(0),
        },
    })
}

/// Writes the battle's wager outcome, pays an ended wager's reward and logs it.
pub fn record_wager_battle(
    profile: &mut BlkBlock,
    wager: &ActiveWager,
    outcome: &WagerBattleOutcome,
    log: LogTarget,
) {
    let reward = &outcome.reward;
    let mut earned: Vec<BlkParam> = Vec::new();
    if reward.wp != 0 {
        earned.push(int_param("wpEarned", reward.wp));
    }
    if reward.gold != 0 {
        earned.push(int_param("goldEarned", reward.gold));
    }
    let mut body_params = vec![
        string_param("rewardType", outcome.result.as_str()),
        string_param("name", &format!("{}Desc", outcome.result.as_str())),
        string_param("id", &wager.id),
        string_param("uid", &wager.uid),
        int_param("numWins", outcome.num_wins),
        int_param("numFails", outcome.num_fails),
    ];
    body_params.extend(earned.iter().cloned());
    append_user_log(
        profile,
        NewUserLogEntry {
            entry_type: EULT_CHARD_AWARD,
            time_sec: log.time_sec,
            room_id: log.room_id,
            body_params,
            body_blocks: Vec::new(),
        },
    );
    if !outcome.ended {
        let Some(record) = item_record_mut(profile, &wager.uid) else {
            return;
        };
        set_int(record, "numWins", outcome.num_wins as i32);
        set_int(record, "numBattles", outcome.num_battles as i32);
        if outcome.num_wins > wager.state.num_wins {
            set_int64(record, "lastWinRoomId", log.room_id);
        }
        return;
    }
    if reward.wp != 0 {
        add_silver_lions(profile, reward.wp);
    }
    if reward.gold != 0 {
        add_golden_eagles(profile, reward.gold);
    }
    if reward.free_rp != 0 {
        add_free_research_points(profile, reward.free_rp);
    }
    // rpRewardParams: no 2.61.0.37 wager has it, and where such points would go is unknown.
    remove_item(profile, &wager.uid);
    let mut params = vec![
        string_param("id", &wager.id),
        string_param("uid", &wager.uid),
        string_param("itemType", "wager"),
        string_param("reason", "consumed"),
    ];
    params.extend(earned);
    append_user_log(
        profile,
        NewUserLogEntry {
            entry_type: EULT_REMOVE_ITEM,
            time_sec: log.time_sec,
            room_id: log.room_id,
            body_params: params,
            body_blocks: Vec::new(),
        },
    );
}

fn string_param(name: &str, value: &str) -> BlkParam {
    BlkParam::new(name, BlkValue::String(value.into()))
}

fn int_param(name: &str, value: i64) -> BlkParam {
    BlkParam::new(name, BlkValue::Int(value as i32))
}
