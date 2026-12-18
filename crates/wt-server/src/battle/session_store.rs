//! In-memory registry of battle sessions created by `match.enqueue` and settled once by
//! `cln_wto_finish_battle`.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-session-store.ts` (AGPL-3.0-or-later).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use crate::game_modes::{ModeDifficulty, UnitClass};

#[derive(Debug, Clone)]
pub struct BattleSession {
    pub session_id: String,
    pub room_id: u64,
    pub user_id: String,
    pub mode_id: u32,
    pub mode_name: String,
    pub economic_name: String,
    pub difficulty: ModeDifficulty,
    pub required_class: UnitClass,
    /// A random battle (the mode's displayType random_battle), as opposed to an event.
    pub random_battle: bool,
    pub mission_name: String,
    pub mission_path: String,
    pub mission_loc_name: Option<String>,
    pub country: String,
    pub started_at_sec: i64,
    pub settled: bool,
}

pub struct NewBattleSession {
    pub user_id: String,
    pub mode_id: u32,
    pub mode_name: String,
    pub economic_name: String,
    pub difficulty: ModeDifficulty,
    pub required_class: UnitClass,
    pub random_battle: bool,
    pub mission_name: String,
    pub mission_path: String,
    pub mission_loc_name: Option<String>,
    pub country: String,
    pub started_at_sec: i64,
}

struct StoreInner {
    sessions: HashMap<String, BattleSession>,
    order: VecDeque<String>,
    pending_by_user: HashMap<String, String>,
}

pub struct BattleSessionStore {
    inner: Mutex<StoreInner>,
    max_retained: usize,
}

impl BattleSessionStore {
    pub fn new(max_retained: usize) -> Self {
        Self {
            inner: Mutex::new(StoreInner {
                sessions: HashMap::new(),
                order: VecDeque::new(),
                pending_by_user: HashMap::new(),
            }),
            max_retained: max_retained.max(1),
        }
    }

    pub fn create(&self, input: NewBattleSession) -> BattleSession {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let room_id = generate_room_id(&inner.sessions);
        let session_id = format!("{room_id:016x}");
        let session = BattleSession {
            session_id: session_id.clone(),
            room_id,
            user_id: input.user_id.clone(),
            mode_id: input.mode_id,
            mode_name: input.mode_name,
            economic_name: input.economic_name,
            difficulty: input.difficulty,
            required_class: input.required_class,
            random_battle: input.random_battle,
            mission_name: input.mission_name,
            mission_path: input.mission_path,
            mission_loc_name: input.mission_loc_name,
            country: input.country,
            started_at_sec: input.started_at_sec,
            settled: false,
        };
        inner.sessions.insert(session_id.clone(), session.clone());
        inner.order.push_back(session_id.clone());
        inner.pending_by_user.insert(input.user_id, session_id);
        while inner.sessions.len() > self.max_retained {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            inner.sessions.remove(&oldest);
        }
        session
    }

    pub fn cancel_pending_for_user(&self, user_id: &str) {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pending_by_user
            .remove(user_id);
    }

    pub fn is_pending(&self, user_id: &str, session_id: &str) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pending_by_user
            .get(user_id)
            .is_some_and(|pending| pending == session_id)
    }

    pub fn clear_pending(&self, user_id: &str, session_id: &str) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if inner
            .pending_by_user
            .get(user_id)
            .is_some_and(|pending| pending == session_id)
        {
            inner.pending_by_user.remove(user_id);
        }
    }

    pub fn find_for_user(&self, session_id: &str, user_id: &str) -> Option<BattleSession> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner
            .sessions
            .get(session_id)
            .filter(|session| session.user_id == user_id)
            .cloned()
    }

    pub fn mark_settled(&self, session_id: &str) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(session) = inner.sessions.get_mut(session_id) {
            session.settled = true;
            let user_id = session.user_id.clone();
            if inner
                .pending_by_user
                .get(&user_id)
                .is_some_and(|pending| pending == session_id)
            {
                inner.pending_by_user.remove(&user_id);
            }
        }
    }
}

fn generate_room_id(existing: &HashMap<String, BattleSession>) -> u64 {
    for _ in 0..64 {
        let mut bytes = [0u8; 8];
        if crate::util::random_bytes(&mut bytes).is_err() {
            continue;
        }
        let raw = u64::from_be_bytes(bytes) & 0x7fff_ffff_ffff_ffff;
        let room_id = if raw == 0 { 1 } else { raw };
        let hex = format!("{room_id:016x}");
        if !existing.contains_key(&hex) {
            return room_id;
        }
    }
    // Fallback when the OS random source fails: a time-derived unique id.
    let mut id = (crate::profile::server_time_now() as u64) & 0x7fff_ffff_ffff_ffff;
    while id == 0 || existing.contains_key(&format!("{id:016x}")) {
        id = id.wrapping_add(1) & 0x7fff_ffff_ffff_ffff;
    }
    id
}
