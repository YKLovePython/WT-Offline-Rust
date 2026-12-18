//! The local battle flow: matchmaking (`match.enqueue`), launch notifications, live battle
//! facts (`wto_battle.fact`), and post-battle settlement (`cln_wto_finish_battle`).
//!
//! Ported from WT-Offline `apps/server/src/battle`, `matching/battle-*.ts`, and the battle
//! datasets (AGPL-3.0-or-later). Offline play is a single local player against AI bots: clans,
//! squadrons, the marketplace and the web store are out of scope and left out.

pub mod boosters;
pub mod coalitions;
pub mod debriefing;
pub mod economy;
pub mod economy_tuning;
pub mod extra_slots;
pub mod items;
pub mod launch_notify;
pub mod live_log;
pub mod matchmaker;
pub mod mission_settings;
pub mod ranks;
pub mod repair;
pub mod report;
pub mod requests;
pub mod result_log;
pub mod rewards;
pub mod rp_investment;
pub mod session_store;
pub mod settlement;
pub mod spawn_score;
pub mod streak_log;
pub mod streaks;
pub mod support_planes;
pub mod tuning;
pub mod wager;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::datasets::{
    load_battle_economy, load_battle_spawn_rules, load_battle_streaks, BattleSpawnRulesData,
    CatalogueVehicle,
};
use crate::error::Result;
use crate::game::GameFiles;
use crate::game_data::GameData;

use economy::{BattleEconomy, RewardMultipliers};
use economy_tuning::BattleEconomyTuning;
use live_log::BattleLiveLogs;
use session_store::BattleSessionStore;
use support_planes::{
    support_plane_modifications, support_plane_units, SupportUnitEquipmentGrants,
};
use tuning::BattleTuning;

/// JavaScript `Math.round` for the reward and timing formulas.
pub fn round_js(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    (value + 0.5).floor() as i64
}

/// JSON number the way JavaScript serializes a number (whole numbers carry no decimal part).
pub fn js_number(value: f64) -> serde_json::Value {
    if !value.is_finite() {
        return serde_json::Value::Null;
    }
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        serde_json::json!(value as i64)
    } else {
        serde_json::json!(value)
    }
}

/// Uniform random integer in `0..bound` (cryptographic source like upstream `randomInt`).
pub fn random_below(bound: usize) -> usize {
    if bound <= 1 {
        return 0;
    }
    let mut buffer = [0u8; 8];
    if crate::util::random_bytes(&mut buffer).is_err() {
        return 0;
    }
    let value = u64::from_be_bytes(buffer);
    (value % bound as u64) as usize
}

/// Heavy static battle data, read on first battle/profile refresh use.
pub struct BattleData {
    pub economy: BattleEconomy,
    pub spawn_rules: BattleSpawnRulesData,
    pub streaks: streaks::BattleStreaks,
    pub support_planes: HashSet<String>,
    pub support_grants: SupportUnitEquipmentGrants,
    pub vehicles: Vec<CatalogueVehicle>,
    pub vehicles_by_name: HashMap<String, CatalogueVehicle>,
    pub tuning: BattleTuning,
    pub economy_tuning: BattleEconomyTuning,
}

pub fn load_battle_data(game: &GameFiles, data: &GameData) -> Result<BattleData> {
    let economy_data = load_battle_economy(game)?;
    let spawn_rules = load_battle_spawn_rules(game)?;
    let streak_definitions = load_battle_streaks(game)?;
    let tuning = BattleTuning::default();
    let economy_tuning = BattleEconomyTuning::default();
    let premium_vehicles = data
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.golden_eagles > 0 || vehicle.premium_pack)
        .map(|vehicle| vehicle.name.clone())
        .collect();
    let economy = BattleEconomy::new(
        economy_data,
        economy_tuning.clone(),
        RewardMultipliers {
            silver_lions: tuning.reward_multiplier_silver_lions,
            research_points: tuning.reward_multiplier_research_points,
        },
        premium_vehicles,
    );
    let streaks = streaks::BattleStreaks::new(streak_definitions, data.vehicles.clone());
    let support_planes = support_plane_units(&spawn_rules);
    let support_grants = support_plane_modifications(&spawn_rules, &data.equipment);
    let vehicles_by_name = data
        .vehicles
        .iter()
        .map(|vehicle| (vehicle.name.clone(), vehicle.clone()))
        .collect();
    Ok(BattleData {
        economy,
        spawn_rules,
        streaks,
        support_planes,
        support_grants,
        vehicles: data.vehicles.clone(),
        vehicles_by_name,
        tuning,
        economy_tuning,
    })
}

/// Shared in-memory battle session registry and live logs (cheap to create; static data is
/// loaded lazily through `GameDataCache::battle_data`).
pub struct BattleState {
    pub sessions: BattleSessionStore,
    pub live_logs: BattleLiveLogs,
    pub launch_gate: Mutex<()>,
}

impl BattleState {
    pub fn new() -> Self {
        Self {
            sessions: BattleSessionStore::new(256),
            live_logs: BattleLiveLogs::new(256),
            launch_gate: Mutex::new(()),
        }
    }
}

impl Default for BattleState {
    fn default() -> Self {
        Self::new()
    }
}
