//! What the local player's client reports while a LocalMP battle runs (`wto_battle.fact`).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-live-log.ts` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use crate::battle::report::{BattleLife, FeedKill, ReportedCombatEvent};

#[derive(Debug, Clone, Default)]
pub struct LiveBattleLog {
    pub events: Vec<ReportedCombatEvent>,
    pub lives: Vec<BattleLife>,
    pub feed: Vec<FeedKill>,
    pub nuclear_strikes: Vec<f64>,
    /// Keys of the awards already announced (`AwardedStreak.key`).
    pub announced: HashSet<String>,
}

struct Inner {
    logs: HashMap<String, LiveBattleLog>,
    order: VecDeque<String>,
}

pub struct BattleLiveLogs {
    inner: Mutex<Inner>,
    max_retained: usize,
}

impl BattleLiveLogs {
    pub fn new(max_retained: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                logs: HashMap::new(),
                order: VecDeque::new(),
            }),
            max_retained: max_retained.max(1),
        }
    }

    pub fn with_log<T>(&self, session_id: &str, run: impl FnOnce(&mut LiveBattleLog) -> T) -> T {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !inner.logs.contains_key(session_id) {
            inner
                .logs
                .insert(session_id.to_string(), LiveBattleLog::default());
            inner.order.push_back(session_id.to_string());
            while inner.logs.len() > self.max_retained {
                let Some(oldest) = inner.order.pop_front() else {
                    break;
                };
                inner.logs.remove(&oldest);
            }
        }
        let log = inner.logs.get_mut(session_id).expect("just inserted");
        run(log)
    }
}
