//! The `EULT_NEW_STREAK` user logs of a settled battle's awards.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-streak-log.ts` (AGPL-3.0-or-later).

use wt_blk::{BlkBlock, BlkParam, BlkValue};

use crate::battle::streaks::AwardedStreak;
use crate::profile::{server_time_now, server_time_to_unix_seconds};
use crate::profile_rules::{append_user_log, NewUserLogEntry, EULT_NEW_STREAK};

const UNLOCKABLE_STREAK: i32 = 21;

pub fn append_streak_logs(profile: &mut BlkBlock, room_id: i64, streaks: &[AwardedStreak]) {
    let time_sec = server_time_to_unix_seconds(server_time_now());
    for streak in streaks {
        let mut body_params = vec![
            BlkParam::new("unlockId", BlkValue::String(streak.id.clone().into())),
            BlkParam::new("unlockType", BlkValue::Int(UNLOCKABLE_STREAK)),
        ];
        if let Some(stage) = streak.stage {
            body_params.push(BlkParam::new("stage", BlkValue::Int(stage)));
        }
        body_params.push(BlkParam::new("wp", BlkValue::Int(streak.wp as i32)));
        body_params.push(BlkParam::new("exp", BlkValue::Int(streak.exp as i32)));
        append_user_log(
            profile,
            NewUserLogEntry {
                entry_type: EULT_NEW_STREAK,
                time_sec,
                room_id,
                body_params,
                body_blocks: Vec::new(),
            },
        );
    }
}
