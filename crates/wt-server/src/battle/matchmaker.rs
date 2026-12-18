//! Pure local-battle matchmaking rules (`match.enqueue`).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-matchmaker.ts` (AGPL-3.0-or-later).

use std::collections::HashSet;

use crate::battle::coalitions::select_battle_coalitions;
use crate::battle::extra_slots::{select_extra_battle_slots, ExtraBattleSlot};
use crate::battle::random_below;
use crate::battle::ranks::{
    active_vehicles_for_mode, is_mode_eligible_for_lineup, lineup_mrank, select_custom_bots,
    BotAircraftLoadout, CustomBotsPool,
};
use crate::battle::session_store::{BattleSessionStore, NewBattleSession};
use crate::battle::spawn_score::{battle_spawn_score, BattleSpawnScore};
use crate::battle::BattleData;
use crate::datasets::MissionHeader;
use crate::game_modes::{DisplayType, GameModes, ModeDifficulty, OfferedGameMode, UnitClass};
use crate::profile::{server_time_now, server_time_to_unix_seconds};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleCrewSlot {
    pub id_in_country: i32,
    pub unit_name: String,
}

pub struct EnqueueBattleInput<'a> {
    pub user_id: &'a str,
    pub mode: &'a OfferedGameMode,
    pub modes: Vec<&'a OfferedGameMode>,
    pub country: String,
    pub slot_vehicles: Vec<String>,
    pub selected_slot: Option<BattleCrewSlot>,
    pub banned_missions: HashSet<String>,
    pub disliked_missions: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct BattleLaunchPlan {
    pub session_id: String,
    pub mode_id: u32,
    pub mode_name: String,
    pub economic_name: String,
    pub mission_name: String,
    /// The mission as the game describes it, including the parameters copied into mission settings.
    pub mission: MissionHeader,
    pub mission_file: String,
    pub mission_type: String,
    pub level: Option<String>,
    pub environment: Option<String>,
    pub weather: Option<String>,
    pub difficulty: String,
    pub country: String,
    pub player_team: i32,
    pub country_allies: String,
    pub country_axis: String,
    pub countries_allies: Vec<String>,
    pub countries_axis: Vec<String>,
    pub symmetric_teams: bool,
    pub min_mrank: i32,
    pub max_mrank: i32,
    pub max_players: i32,
    pub max_bots: i32,
    pub tank_bot_respawns: i32,
    pub air_bot_respawns: i32,
    pub use_tank_bots: bool,
    pub use_ship_bots: bool,
    pub use_spawn_score: bool,
    pub spawn_score: Option<BattleSpawnScore>,
    pub custom_bots: CustomBotsPool,
    pub selected_slot: Option<BattleCrewSlot>,
    pub extra_battle_slots: Vec<ExtraBattleSlot>,
}

pub type MatchmakeOutcome = Result<BattleLaunchPlan, String>;
pub type AircraftLoadoutLoader<'a> =
    &'a dyn Fn(&[String]) -> Result<std::collections::HashMap<String, BotAircraftLoadout>, String>;

pub struct BattleMatchmaker<'a> {
    game_modes: &'a GameModes,
    data: &'a BattleData,
    sessions: &'a BattleSessionStore,
}

impl<'a> BattleMatchmaker<'a> {
    pub fn new(
        game_modes: &'a GameModes,
        data: &'a BattleData,
        sessions: &'a BattleSessionStore,
    ) -> Self {
        Self {
            game_modes,
            data,
            sessions,
        }
    }

    pub fn enqueue(&self, input: &EnqueueBattleInput<'_>) -> MatchmakeOutcome {
        self.enqueue_with_loader(input, &|_| Ok(std::collections::HashMap::new()))
    }

    pub fn enqueue_with_loader(
        &self,
        input: &EnqueueBattleInput<'_>,
        load_aircraft_loadouts: AircraftLoadoutLoader<'_>,
    ) -> MatchmakeOutcome {
        let known_countries = self.game_modes.countries();
        if !known_countries
            .iter()
            .any(|country| country == &input.country)
        {
            return Err("BAD_PARAMS".to_string());
        }
        let candidates: Vec<&OfferedGameMode> = if input.modes.is_empty() {
            vec![input.mode]
        } else {
            input.modes.clone()
        };
        let pvp_modes: Vec<&OfferedGameMode> = candidates
            .into_iter()
            .filter(|mode| {
                mode.declaration.display_type != DisplayType::PveBattle
                    && !two_sided_missions_of(mode, None).is_empty()
            })
            .collect();
        if pvp_modes.is_empty() {
            return Err("PVE_NOT_SUPPORTED".to_string());
        }
        let selected_name = input
            .selected_slot
            .as_ref()
            .map(|slot| slot.unit_name.as_str());
        let chosen_mode = self
            .pick_queued_mode(&pvp_modes, &input.slot_vehicles, selected_name)
            .ok_or_else(|| "BAD_PARAMS".to_string())?;
        let declaration = &chosen_mode.declaration;
        let active_vehicles = active_vehicles_for_mode(
            declaration,
            &input.slot_vehicles,
            selected_name,
            &self.data.vehicles_by_name,
        );
        let player_mrank = lineup_mrank(
            &active_vehicles,
            &self.data.vehicles_by_name,
            declaration.difficulty,
            declaration.required_class,
            declaration.allowed_classes,
        );
        let spread = self.data.tuning.br_spread_mrank;
        let min_mrank = declaration
            .min_queue_mrank
            .unwrap_or(0)
            .max(player_mrank - spread);
        let room_ceiling = chosen_mode
            .mission_ranks
            .as_ref()
            .map(|ranks| ranks.max_mrank)
            .unwrap_or(i32::MAX);
        let max_mrank = min_mrank
            .max(player_mrank)
            .max(room_ceiling.min(player_mrank + spread));
        let missions = two_sided_missions_of(chosen_mode, Some(max_mrank));
        if missions.is_empty() {
            return Err("NO_MISSION_FOR_BR".to_string());
        }
        let mission = pick_mission(&missions, &input.banned_missions, &input.disliked_missions);
        let coalitions =
            select_battle_coalitions(&crate::battle::coalitions::CoalitionPairingInput {
                vehicles: &self.data.vehicles,
                known_countries,
                player_country: &input.country,
                difficulty: declaration.difficulty,
                required_class: declaration.required_class,
                player_mrank,
                min_mrank,
                max_mrank,
                tuning: &self.data.tuning,
            });
        let mut bot_countries = coalitions.countries_allies.clone();
        bot_countries.extend(coalitions.countries_axis.iter().cloned());
        let query = crate::battle::ranks::BotPoolQuery {
            difficulty: declaration.difficulty,
            required_class: declaration.required_class,
            allowed_classes: declaration.allowed_classes.to_vec(),
            countries: bot_countries,
            center_mrank: player_mrank,
            min_mrank,
            max_mrank,
            limit_per_type: self.data.tuning.bot_pool_limit_per_type,
        };
        let mut custom_bots = select_custom_bots(&self.data.vehicles, &query, None);
        if declaration.required_class == UnitClass::Aircraft
            && declaration.allow_bot_aircraft_loadouts != Some(false)
            && !custom_bots.aircrafts.is_empty()
        {
            let names: Vec<String> = custom_bots
                .aircrafts
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
            let loadouts = load_aircraft_loadouts(&names)?;
            custom_bots = select_custom_bots(&self.data.vehicles, &query, Some(&loadouts));
        }
        Ok(self.build_launch_plan(
            input,
            chosen_mode,
            mission,
            coalitions,
            player_mrank,
            min_mrank,
            max_mrank,
            custom_bots,
        ))
    }

    fn pick_queued_mode<'b>(
        &self,
        candidates: &[&'b OfferedGameMode],
        slot_vehicles: &[String],
        selected_slot_vehicle: Option<&str>,
    ) -> Option<&'b OfferedGameMode> {
        let pool: Vec<&'b OfferedGameMode> = candidates
            .iter()
            .copied()
            .filter(|mode| {
                is_mode_eligible_for_lineup(
                    &mode.declaration,
                    slot_vehicles,
                    selected_slot_vehicle,
                    &self.data.vehicles_by_name,
                )
            })
            .collect();
        if pool.is_empty() {
            return candidates
                .iter()
                .copied()
                .find(|mode| mode.declaration.multi_slot != Some(false));
        }
        let classics: Vec<&'b OfferedGameMode> = pool
            .iter()
            .copied()
            .filter(|mode| mode.declaration.tag.unwrap_or("").is_empty())
            .collect();
        let sub_modes: Vec<&'b OfferedGameMode> = pool
            .iter()
            .copied()
            .filter(|mode| !mode.declaration.tag.unwrap_or("").is_empty())
            .collect();
        if !sub_modes.is_empty() && !classics.is_empty() {
            let threshold = (self.data.tuning.sub_mode_chance * 1_000_000.0).round();
            let use_sub_mode = (random_below(1_000_000) as f64) < threshold;
            let bucket = if use_sub_mode { &sub_modes } else { &classics };
            return Some(bucket[random_below(bucket.len())]);
        }
        Some(pool[random_below(pool.len())])
    }

    #[allow(clippy::too_many_arguments)]
    fn build_launch_plan(
        &self,
        input: &EnqueueBattleInput<'_>,
        chosen_mode: &OfferedGameMode,
        mission: MissionHeader,
        coalitions: crate::battle::coalitions::CoalitionPairing,
        player_mrank: i32,
        min_mrank: i32,
        max_mrank: i32,
        custom_bots: CustomBotsPool,
    ) -> BattleLaunchPlan {
        let declaration = &chosen_mode.declaration;
        let tuning = &self.data.tuning;
        let desired_players = if declaration.is_small_teams {
            tuning.small_teams_max_players
        } else {
            tuning.max_players
        };
        let max_players = desired_players.min(max_slots_for_mission(&mission, desired_players));
        let max_bots = tuning.max_bots.min((max_players - 1).max(1));
        let mission_loc_name = resolve_mission_loc_name(&mission);
        let environment = declaration
            .environment_override
            .map(str::to_string)
            .or_else(|| mission.environment.clone());
        let session = self.sessions.create(NewBattleSession {
            user_id: input.user_id.to_string(),
            mode_id: declaration.game_mode_id,
            mode_name: declaration.name.to_string(),
            economic_name: declaration.economic_name.to_string(),
            difficulty: declaration.difficulty,
            required_class: declaration.required_class,
            random_battle: declaration.display_type == DisplayType::RandomBattle,
            mission_name: mission.name.clone(),
            mission_path: mission.path.clone(),
            mission_loc_name,
            country: input.country.clone(),
            started_at_sec: server_time_to_unix_seconds(server_time_now()),
        });
        let allowed_set: HashSet<UnitClass> = declaration.allowed_classes.iter().copied().collect();
        let extra_battle_slots =
            select_extra_battle_slots(&crate::battle::extra_slots::ExtraBattleSlotsInput {
                country: &input.country,
                slot_vehicles: &input.slot_vehicles,
                declaration,
                player_mrank,
                session_max_mrank: max_mrank,
                vehicles_by_name: &self.data.vehicles_by_name,
                rules: &self.data.spawn_rules,
                strike_ucav_modes: &tuning.strike_ucav_modes,
                strike_ucav_session_mrank_allowance: tuning.strike_ucav_session_mrank_allowance,
                strike_ucav_spawn_score: tuning.strike_ucav_spawn_score,
            });
        let use_spawn_score = declaration.required_class == UnitClass::Tank
            && declaration.difficulty == ModeDifficulty::Realistic;
        let spawn_score = if use_spawn_score {
            Some(battle_spawn_score(
                &input.slot_vehicles,
                &extra_battle_slots,
                max_mrank,
                &self.data.vehicles_by_name,
                &self.data.spawn_rules.spawn_score,
            ))
        } else {
            None
        };
        BattleLaunchPlan {
            session_id: session.session_id,
            mode_id: declaration.game_mode_id,
            mode_name: declaration.name.to_string(),
            economic_name: declaration.economic_name.to_string(),
            mission_name: mission.name.clone(),
            mission_file: mission.path.clone(),
            mission_type: mission
                .mission_type
                .clone()
                .unwrap_or_else(|| "domination".to_string()),
            level: mission.level.clone(),
            environment,
            weather: mission.weather.clone(),
            difficulty: declaration.difficulty.mission_name().to_string(),
            country: input.country.clone(),
            player_team: coalitions.player_team,
            country_allies: coalitions.country_allies,
            country_axis: coalitions.country_axis,
            countries_allies: coalitions.countries_allies,
            countries_axis: coalitions.countries_axis,
            symmetric_teams: coalitions.symmetric_teams,
            min_mrank,
            max_mrank,
            max_players,
            max_bots,
            tank_bot_respawns: tuning.tank_bot_respawns,
            air_bot_respawns: if declaration.multi_slot == Some(false) {
                crate::game_modes::SINGLE_SPAWN
            } else {
                tuning.air_bot_respawns
            },
            use_tank_bots: allowed_set.contains(&UnitClass::Tank),
            use_ship_bots: allowed_set.contains(&UnitClass::Ship),
            use_spawn_score,
            spawn_score,
            custom_bots,
            selected_slot: if declaration.multi_slot == Some(false) {
                input.selected_slot.clone()
            } else {
                None
            },
            extra_battle_slots,
            mission,
        }
    }
}

fn two_sided_missions_of(mode: &OfferedGameMode, room_mrank: Option<i32>) -> Vec<MissionHeader> {
    mode.missions
        .iter()
        .filter(|mission| {
            if mission.player_slots_team_a == 0 || mission.player_slots_team_b == 0 {
                return false;
            }
            match (room_mrank, &mode.mission_ranks) {
                (Some(room_mrank), Some(mission_ranks)) => mission_ranks
                    .by_mission
                    .get(&mission.name)
                    .is_some_and(|ranges| {
                        ranges.iter().any(|range| {
                            room_mrank >= range.min_mrank && room_mrank <= range.max_mrank
                        })
                    }),
                _ => true,
            }
        })
        .cloned()
        .collect()
}

pub fn pick_mission(
    missions: &[MissionHeader],
    banned: &HashSet<String>,
    disliked: &HashSet<String>,
) -> MissionHeader {
    let unbanned: Vec<&MissionHeader> = missions
        .iter()
        .filter(|mission| !banned.contains(&mission.name))
        .collect();
    let pool_after_ban: Vec<&MissionHeader> = if unbanned.is_empty() {
        missions.iter().collect()
    } else {
        unbanned
    };
    let preferred: Vec<&MissionHeader> = pool_after_ban
        .iter()
        .copied()
        .filter(|mission| !disliked.contains(&mission.name))
        .collect();
    let pool = if preferred.is_empty() {
        pool_after_ban
    } else {
        preferred
    };
    pool[random_below(pool.len())].clone()
}

fn max_slots_for_mission(mission: &MissionHeader, desired_max_players: i32) -> i32 {
    let team_a = mission.player_slots_team_a as i32;
    let team_b = mission.player_slots_team_b as i32;
    desired_max_players
        .min(team_a.min(team_b).saturating_mul(2))
        .max(2)
}

fn resolve_mission_loc_name(mission: &MissionHeader) -> Option<String> {
    if let Some(loc_name) = mission.loc_name.as_deref().filter(|text| !text.is_empty()) {
        return Some(loc_name.to_string());
    }
    let postfix = mission.postfix.as_deref().filter(|text| !text.is_empty())?;
    if mission.name.ends_with(postfix) {
        let base_name = &mission.name[..mission.name.len() - postfix.len()];
        if !base_name.is_empty() {
            return Some(format!("missions/{postfix};missions/{base_name}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::economy::{BattleEconomy, RewardMultipliers};
    use crate::battle::economy_tuning::BattleEconomyTuning;
    use crate::battle::streaks::BattleStreaks;
    use crate::battle::tuning::BattleTuning;
    use crate::battle::BattleData;
    use crate::datasets::{
        BattleEconomyData, BattleSpawnRulesData, CatalogueVehicle, MissionCategory, MissionHeader,
        MultiplayerMissions, PerDifficulty, VehicleEconomy,
    };
    use crate::game_modes::GameModes;
    use std::collections::{HashMap, HashSet};

    fn mission(name: &str) -> MissionHeader {
        MissionHeader {
            name: name.to_string(),
            path: format!("gamedata/missions/cta/planes/arcade/{name}.blk"),
            level: Some("test_level".to_string()),
            mission_type: Some("domination".to_string()),
            environment: Some("day".to_string()),
            weather: None,
            loc_name: Some(format!("missions/{name}")),
            postfix: None,
            country_axis: None,
            country_allies: None,
            time_limit: None,
            allowed_unit_types: HashMap::from([("isAirplanesAllowed".to_string(), true)]),
            difficulty_overrides: Vec::new(),
            player_slots_team_a: 8,
            player_slots_team_b: 8,
            mission_params: Vec::new(),
            difficulty_params: HashMap::new(),
            airfield_layouts: Vec::new(),
            airfield_layout_problem: None,
        }
    }

    fn fixture_modes() -> GameModes {
        let missions = MultiplayerMissions {
            categories: vec![MissionCategory {
                name: "air_dom".to_string(),
                flags: HashMap::new(),
                missions: vec!["m1".to_string(), "m2".to_string()],
            }],
            missions: HashMap::from([
                ("m1".to_string(), mission("m1")),
                ("m2".to_string(), mission("m2")),
            ]),
        };
        GameModes::new(
            &missions,
            vec!["country_usa".to_string(), "country_germany".to_string()],
            17,
            &mut |_| {},
        )
    }

    fn vehicle() -> CatalogueVehicle {
        CatalogueVehicle {
            name: "v".to_string(),
            country: "country_usa".to_string(),
            unit_class: "exp_fighter".to_string(),
            rank: 1,
            requires: None,
            research_points: 0,
            silver_lions: 0,
            golden_eagles: 0,
            premium_pack: false,
            gift: false,
            event: false,
            research_type: None,
            in_tech_tree: true,
            tree_order: 0,
            required_unlock: None,
            parts: Vec::new(),
            only_shown_when_owned: false,
            open_cost_gold: 0,
            min_open_cost_gold: 0,
            economic_rank: 5,
            economic_rank_arcade: 5,
            economic_rank_historical: 5,
            economic_rank_simulation: 5,
            economic_rank_tank_historical: None,
            economic_rank_tank_simulation: None,
        }
    }

    fn battle_data() -> BattleData {
        let vehicles = vec![vehicle()];
        let vehicles_by_name = vehicles
            .iter()
            .map(|vehicle| (vehicle.name.clone(), vehicle.clone()))
            .collect();
        let economy_data = BattleEconomyData {
            vehicles: HashMap::from([(
                "v".to_string(),
                VehicleEconomy {
                    unit_class: "exp_fighter".to_string(),
                    exp_mul: 1.0,
                    reward_mul: PerDifficulty {
                        arcade: 1.0,
                        historical: 1.0,
                        simulation: 1.0,
                    },
                    battle_time_award: PerDifficulty::default(),
                    timed_award: PerDifficulty::default(),
                },
            )]),
            kill_silver_lions: 100.0,
            ai_kill_k: 1.0,
            win_k: 1.0,
            defeat_k: 1.0,
            premium_silver_lions_mul: 1.0,
            premium_research_mul: 1.0,
            talisman_research_mul: 1.0,
            silver_lions_class_factors: HashMap::new(),
            research_class_factors: HashMap::new(),
            research_per_second_win: 1.0,
            research_per_second_playing: 0.5,
            crew_exp_mul: PerDifficulty::default(),
            free_research_divisor: 1.0,
            skill_bonus: HashMap::new(),
        };
        BattleData {
            economy: BattleEconomy::new(
                economy_data,
                BattleEconomyTuning::default(),
                RewardMultipliers {
                    silver_lions: 1.0,
                    research_points: 1.0,
                },
                HashSet::new(),
            ),
            spawn_rules: BattleSpawnRulesData::default(),
            streaks: BattleStreaks::new(Vec::new(), vehicles.clone()),
            support_planes: HashSet::new(),
            support_grants: Default::default(),
            vehicles,
            vehicles_by_name,
            tuning: BattleTuning::default(),
            economy_tuning: BattleEconomyTuning::default(),
        }
    }

    #[test]
    fn missions_honor_banned_and_disliked_preferences_with_fallbacks() {
        let m1 = mission("m1");
        let m2 = mission("m2");
        let missions = vec![m1, m2];
        let banned = HashSet::from(["m1".to_string()]);
        let picked = pick_mission(&missions, &banned, &HashSet::new());
        assert_eq!(picked.name, "m2");
        let disliked = HashSet::from(["m2".to_string()]);
        let picked = pick_mission(&missions, &HashSet::new(), &disliked);
        assert_eq!(picked.name, "m1");
        // All banned: the preference is ignored rather than failing matchmaking.
        let all_banned = HashSet::from(["m1".to_string(), "m2".to_string()]);
        let picked = pick_mission(&missions, &all_banned, &HashSet::new());
        assert!(picked.name == "m1" || picked.name == "m2");
    }

    #[test]
    fn enqueue_creates_a_pending_session_and_launch_plan() {
        let modes = fixture_modes();
        let mode = modes.by_name("air_arcade").expect("air arcade offered");
        let data = battle_data();
        let sessions = BattleSessionStore::new(256);
        let matchmaker = BattleMatchmaker::new(&modes, &data, &sessions);
        let input = EnqueueBattleInput {
            user_id: "1",
            mode,
            modes: vec![mode],
            country: "country_usa".to_string(),
            slot_vehicles: vec!["v".to_string()],
            selected_slot: None,
            banned_missions: HashSet::new(),
            disliked_missions: HashSet::new(),
        };
        let launch = matchmaker.enqueue(&input).expect("matches");
        assert_eq!(launch.mode_id, 1);
        assert_eq!(launch.mode_name, "air_arcade");
        assert!(launch.mission_name == "m1" || launch.mission_name == "m2");
        assert!(launch.player_team == 1 || launch.player_team == 2);
        assert_eq!(launch.min_mrank, 2);
        assert_eq!(launch.max_mrank, 8);
        assert!(launch.max_players <= 16);
        assert!(launch.max_players >= 2);
        assert!(sessions.is_pending("1", &launch.session_id));
        assert!(sessions.find_for_user(&launch.session_id, "1").is_some());
        assert!(sessions.find_for_user(&launch.session_id, "2").is_none());
        sessions.cancel_pending_for_user("1");
        assert!(!sessions.is_pending("1", &launch.session_id));
    }
}
