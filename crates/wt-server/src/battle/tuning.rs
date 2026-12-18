//! Offline battle defaults from `tuning/battle.jsonc` (kept as Rust constants).

#[derive(Debug, Clone, PartialEq)]
pub struct BattleTuning {
    pub reward_multiplier_silver_lions: f64,
    pub reward_multiplier_research_points: f64,
    pub max_players: i32,
    pub max_bots: i32,
    pub small_teams_max_players: i32,
    pub sub_mode_chance: f64,
    pub br_spread_mrank: i32,
    pub fixed_air_realistic_max_mrank: i32,
    pub bot_pool_limit_per_type: usize,
    pub rb_coalition_min_countries: i32,
    pub rb_coalition_max_countries: i32,
    pub rb_ground_mixed_chance: f64,
    pub rb_air_mixed_chance: f64,
    pub rb_naval_mixed_chance: f64,
    pub sim_cold_war_min_mrank: i32,
    pub strike_ucav_modes: Vec<String>,
    pub strike_ucav_session_mrank_allowance: i32,
    pub strike_ucav_spawn_score: i32,
    pub tank_bot_respawns: i32,
    pub air_bot_respawns: i32,
}

impl Default for BattleTuning {
    fn default() -> Self {
        Self {
            reward_multiplier_silver_lions: 1.0,
            reward_multiplier_research_points: 1.0,
            max_players: 32,
            max_bots: 31,
            small_teams_max_players: 16,
            sub_mode_chance: 0.5,
            br_spread_mrank: 3,
            fixed_air_realistic_max_mrank: 17,
            bot_pool_limit_per_type: 80,
            rb_coalition_min_countries: 2,
            rb_coalition_max_countries: 5,
            rb_ground_mixed_chance: 0.08,
            rb_air_mixed_chance: 0.25,
            rb_naval_mixed_chance: 0.70,
            sim_cold_war_min_mrank: 18,
            strike_ucav_modes: vec!["tank_event_in_random_battles_historical".to_string()],
            strike_ucav_session_mrank_allowance: 0,
            strike_ucav_spawn_score: 750,
            tank_bot_respawns: 3,
            air_bot_respawns: 2,
        }
    }
}
