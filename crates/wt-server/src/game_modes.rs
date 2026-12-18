//! The offline game-mode catalogue and the mode definitions the matching server sends to
//! the client (`wtmm_static.fetch_game_modes_digest`, `match.fetch_game_modes_info`).
//!
//! Ported from WT-Offline `apps/server/src/game-modes` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use crate::datasets::{MissionHeader, MultiplayerMissions, AIR_HISTORICAL_MISSION_FOLDER};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitClass {
    Aircraft,
    Tank,
    Ship,
    Helicopter,
}

impl UnitClass {
    pub fn as_str(self) -> &'static str {
        match self {
            UnitClass::Aircraft => "aircraft",
            UnitClass::Tank => "tank",
            UnitClass::Ship => "ship",
            UnitClass::Helicopter => "helicopter",
        }
    }

    fn allowed_switch(self) -> &'static str {
        match self {
            UnitClass::Aircraft => "isAirplanesAllowed",
            UnitClass::Tank => "isTanksAllowed",
            UnitClass::Ship => "isShipsAllowed",
            UnitClass::Helicopter => "isHelicoptersAllowed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeDifficulty {
    Arcade,
    Realistic,
    Simulator,
}

impl ModeDifficulty {
    pub fn matching_name(self) -> &'static str {
        match self {
            ModeDifficulty::Arcade => "arcade",
            ModeDifficulty::Realistic => "realistic",
            ModeDifficulty::Simulator => "simulation",
        }
    }

    pub fn mission_name(self) -> &'static str {
        match self {
            ModeDifficulty::Arcade => "arcade",
            ModeDifficulty::Realistic => "realistic",
            ModeDifficulty::Simulator => "hardcore",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayType {
    RandomBattle,
    PveBattle,
    Regular,
}

impl DisplayType {
    pub fn as_str(self) -> &'static str {
        match self {
            DisplayType::RandomBattle => "random_battle",
            DisplayType::PveBattle => "pve_battle",
            DisplayType::Regular => "regular",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionPattern {
    EndsWithIgnoreCase(&'static str),
    StartsWithIgnoreCase(&'static str),
    ContainsIgnoreCase(&'static str),
}

impl MissionPattern {
    pub fn matches(self, name: &str) -> bool {
        let name = name.to_lowercase();
        match self {
            MissionPattern::EndsWithIgnoreCase(suffix) => name.ends_with(&suffix.to_lowercase()),
            MissionPattern::StartsWithIgnoreCase(prefix) => {
                name.starts_with(&prefix.to_lowercase())
            }
            MissionPattern::ContainsIgnoreCase(part) => name.contains(&part.to_lowercase()),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MissionSelection {
    pub categories: &'static [&'static str],
    pub require_allowed: &'static [UnitClass],
    pub include: Option<MissionPattern>,
    pub exclude: Option<MissionPattern>,
    pub rank_by_airfield_layout: bool,
}

#[derive(Debug, Clone)]
pub struct GameModeDeclaration {
    pub game_mode_id: u32,
    pub name: &'static str,
    pub tag: Option<&'static str>,
    pub economic_name: &'static str,
    pub loc_name: &'static str,
    pub difficulty: ModeDifficulty,
    pub display_type: DisplayType,
    pub chapter: Option<&'static str>,
    pub multi_slot: Option<bool>,
    pub allow_bot_aircraft_loadouts: Option<bool>,
    pub min_mrank_for_night_battles: Option<i32>,
    pub min_mrank_for_small_teams_battles: Option<i32>,
    pub min_crafts_to_play: Option<i32>,
    pub allowed_craft_min_mrank: &'static [(UnitClass, i32)],
    pub team_size_override: Option<(usize, usize)>,
    pub min_queue_mrank: Option<i32>,
    pub environment_override: Option<&'static str>,
    pub is_small_teams: bool,
    pub required_class: UnitClass,
    pub allowed_classes: &'static [UnitClass],
    pub missions: MissionSelection,
}

const AIR_CLASSES: &[UnitClass] = &[UnitClass::Aircraft];
const GROUND_CLASSES: &[UnitClass] = &[UnitClass::Tank, UnitClass::Aircraft, UnitClass::Helicopter];
const NAVAL_CLASSES: &[UnitClass] = &[UnitClass::Ship, UnitClass::Aircraft];

const AIR_BATTLE_CATEGORIES: &[&str] = &[
    "air_dom",
    "airfield_dom",
    "ground_strike",
    "base_dom",
    "air_conq",
];
const AIR_REALISTIC_CATEGORIES: &[&str] = &["base_dom"];
const GROUND_BATTLE_CATEGORIES: &[&str] = &["air_ground_Dom", "air_ground_Conq", "air_ground_Bttl"];
const NAVAL_BATTLE_CATEGORIES: &[&str] = &["air_naval_Dom", "air_naval_Conq", "air_naval_Tdm"];
const BULLET_HELL_CATEGORIES: &[&str] = &["bullet_hell"];
const NUCLEAR_ESCALATION_CATEGORIES: &[&str] = &["nuclear_escalation"];
const NAVAL_EC_CATEGORIES: &[&str] = &["naval_n2m"];

const AIR_BATTLE_MISSIONS: MissionSelection = MissionSelection {
    categories: AIR_BATTLE_CATEGORIES,
    require_allowed: &[UnitClass::Aircraft],
    include: None,
    exclude: Some(MissionPattern::ContainsIgnoreCase("newbie")),
    rank_by_airfield_layout: false,
};

const AIR_REALISTIC_MISSIONS: MissionSelection = MissionSelection {
    categories: AIR_REALISTIC_CATEGORIES,
    require_allowed: &[UnitClass::Aircraft],
    include: None,
    exclude: Some(MissionPattern::ContainsIgnoreCase("newbie")),
    rank_by_airfield_layout: true,
};

const GROUND_BATTLE_MISSIONS: MissionSelection = MissionSelection {
    categories: GROUND_BATTLE_CATEGORIES,
    require_allowed: &[UnitClass::Tank],
    include: None,
    exclude: Some(MissionPattern::ContainsIgnoreCase("newbie")),
    rank_by_airfield_layout: false,
};

const NAVAL_BATTLE_MISSIONS: MissionSelection = MissionSelection {
    categories: NAVAL_BATTLE_CATEGORIES,
    require_allowed: &[UnitClass::Ship],
    include: None,
    exclude: Some(MissionPattern::ContainsIgnoreCase("newbie")),
    rank_by_airfield_layout: false,
};

const BULLET_HELL_MISSIONS: MissionSelection = MissionSelection {
    categories: BULLET_HELL_CATEGORIES,
    require_allowed: &[UnitClass::Aircraft],
    include: None,
    exclude: None,
    rank_by_airfield_layout: false,
};

const NUCLEAR_ESCALATION_MISSIONS: MissionSelection = MissionSelection {
    categories: NUCLEAR_ESCALATION_CATEGORIES,
    require_allowed: &[UnitClass::Aircraft],
    include: None,
    exclude: None,
    rank_by_airfield_layout: false,
};

const NAVAL_EC_MISSIONS: MissionSelection = MissionSelection {
    categories: NAVAL_EC_CATEGORIES,
    require_allowed: &[UnitClass::Ship],
    include: None,
    exclude: None,
    rank_by_airfield_layout: false,
};

const MIN_MRANK_NIGHT_BATTLES: i32 = 27;
const MIN_MRANK_SMALL_TEAMS: i32 = 27;
const MIN_MRANK_BULLET_HELL: i32 = 22;
const MIN_CRAFTS_BULLET_HELL: i32 = 2;
const MIN_MRANK_NUCLEAR_ESCALATION: i32 = 23;
const MIN_MRANK_NAVAL_EC: i32 = 7;

/// SINGLE_SPAWN (`globals/missions/respawnCountModes.nut`).
pub const SINGLE_SPAWN: i32 = 1;

pub fn game_mode_catalogue() -> Vec<GameModeDeclaration> {
    let mut modes = Vec::new();
    // Random battles.
    let air = GameModeDeclaration {
        game_mode_id: 1,
        name: "air_arcade",
        tag: None,
        economic_name: "air_arcade",
        loc_name: "missions/air_event_arcade",
        difficulty: ModeDifficulty::Arcade,
        display_type: DisplayType::RandomBattle,
        chapter: None,
        multi_slot: None,
        allow_bot_aircraft_loadouts: None,
        min_mrank_for_night_battles: None,
        min_mrank_for_small_teams_battles: None,
        min_crafts_to_play: None,
        allowed_craft_min_mrank: &[],
        team_size_override: None,
        min_queue_mrank: None,
        environment_override: None,
        is_small_teams: false,
        required_class: UnitClass::Aircraft,
        allowed_classes: AIR_CLASSES,
        missions: AIR_BATTLE_MISSIONS,
    };
    modes.push(air.clone());
    let air_realistic = GameModeDeclaration {
        game_mode_id: 2,
        name: "air_realistic",
        economic_name: "air_realistic",
        loc_name: "missions/air_event_historical",
        difficulty: ModeDifficulty::Realistic,
        multi_slot: Some(false),
        min_mrank_for_small_teams_battles: Some(MIN_MRANK_SMALL_TEAMS),
        missions: AIR_REALISTIC_MISSIONS,
        ..air.clone()
    };
    modes.push(air_realistic.clone());

    let ground = GameModeDeclaration {
        game_mode_id: 3,
        name: "tank_event_in_random_battles_arcade",
        tag: None,
        economic_name: "tank_event_in_random_battles_arcade",
        loc_name: "missions/tank_event_in_random_battles_arcade",
        difficulty: ModeDifficulty::Arcade,
        display_type: DisplayType::RandomBattle,
        chapter: None,
        multi_slot: None,
        allow_bot_aircraft_loadouts: None,
        min_mrank_for_night_battles: None,
        min_mrank_for_small_teams_battles: None,
        min_crafts_to_play: None,
        allowed_craft_min_mrank: &[],
        team_size_override: None,
        min_queue_mrank: None,
        environment_override: None,
        is_small_teams: false,
        required_class: UnitClass::Tank,
        allowed_classes: GROUND_CLASSES,
        missions: GROUND_BATTLE_MISSIONS,
    };
    modes.push(ground.clone());
    let mut ground_rb = ground.clone();
    ground_rb.game_mode_id = 4;
    ground_rb.name = "tank_event_in_random_battles_historical";
    ground_rb.economic_name = "tank_random_battles_historical_base";
    ground_rb.loc_name = "missions/tank_event_in_random_battles_historical";
    ground_rb.difficulty = ModeDifficulty::Realistic;
    ground_rb.min_mrank_for_night_battles = Some(MIN_MRANK_NIGHT_BATTLES);
    modes.push(ground_rb);

    let naval = GameModeDeclaration {
        game_mode_id: 5,
        name: "ship_event_in_random_battles_arcade",
        tag: None,
        economic_name: "ship_event_in_random_battles_arcade",
        loc_name: "missions/ship_event_arcade",
        difficulty: ModeDifficulty::Arcade,
        display_type: DisplayType::RandomBattle,
        chapter: None,
        multi_slot: None,
        allow_bot_aircraft_loadouts: None,
        min_mrank_for_night_battles: None,
        min_mrank_for_small_teams_battles: None,
        min_crafts_to_play: None,
        allowed_craft_min_mrank: &[],
        team_size_override: None,
        min_queue_mrank: None,
        environment_override: None,
        is_small_teams: false,
        required_class: UnitClass::Ship,
        allowed_classes: NAVAL_CLASSES,
        missions: NAVAL_BATTLE_MISSIONS,
    };
    modes.push(naval.clone());
    let mut naval_rb = naval.clone();
    naval_rb.game_mode_id = 6;
    naval_rb.name = "ship_event_in_random_battles_realistic";
    naval_rb.economic_name = "ship_event_in_random_battles_realistic";
    naval_rb.loc_name = "missions/ship_event_historical";
    naval_rb.difficulty = ModeDifficulty::Realistic;
    modes.push(naval_rb);

    // Sub-game-modes.
    let mut night = ground.clone();
    night.game_mode_id = 101;
    night.name = "tank_event_in_random_battles_historical";
    night.tag = Some("regular_with_night_tank_realistic");
    night.economic_name = "tank_random_battles_historical_base";
    night.loc_name = "missions/tank_event_in_random_battles_historical";
    night.difficulty = ModeDifficulty::Realistic;
    night.min_queue_mrank = Some(MIN_MRANK_NIGHT_BATTLES);
    night.environment_override = Some("Night");
    modes.push(night);

    let mut small_teams = modes[1].clone();
    small_teams.game_mode_id = 102;
    small_teams.name = "air_realistic";
    small_teams.tag = Some("small_teams_air_realistic");
    small_teams.economic_name = "air_realistic";
    small_teams.loc_name = "missions/air_event_historical";
    small_teams.difficulty = ModeDifficulty::Realistic;
    small_teams.multi_slot = Some(false);
    small_teams.team_size_override = Some((6, 12));
    small_teams.min_queue_mrank = Some(MIN_MRANK_SMALL_TEAMS);
    small_teams.is_small_teams = true;
    small_teams.min_mrank_for_small_teams_battles = None;
    small_teams.allowed_craft_min_mrank = &[];
    small_teams.allowed_classes = AIR_CLASSES;
    small_teams.missions = AIR_REALISTIC_MISSIONS;
    modes.push(small_teams);

    let mut nuclear = modes[1].clone();
    nuclear.game_mode_id = 103;
    nuclear.tag = Some("nuclear_escalation_air_realistic");
    nuclear.multi_slot = None;
    nuclear.min_mrank_for_small_teams_battles = None;
    nuclear.allowed_craft_min_mrank = &[(UnitClass::Aircraft, MIN_MRANK_NUCLEAR_ESCALATION)];
    nuclear.min_queue_mrank = Some(MIN_MRANK_NUCLEAR_ESCALATION);
    nuclear.missions = NUCLEAR_ESCALATION_MISSIONS;
    modes.push(nuclear);

    let mut bullet_hell = modes[1].clone();
    bullet_hell.game_mode_id = 104;
    bullet_hell.tag = Some("bullet_hell_air_realistic");
    bullet_hell.multi_slot = None;
    bullet_hell.min_mrank_for_small_teams_battles = None;
    bullet_hell.min_crafts_to_play = Some(MIN_CRAFTS_BULLET_HELL);
    bullet_hell.allow_bot_aircraft_loadouts = Some(false);
    bullet_hell.allowed_craft_min_mrank = &[(UnitClass::Aircraft, MIN_MRANK_BULLET_HELL)];
    bullet_hell.min_queue_mrank = Some(MIN_MRANK_BULLET_HELL);
    bullet_hell.missions = BULLET_HELL_MISSIONS;
    modes.push(bullet_hell);

    let mut naval_ec_ab = modes[4].clone();
    naval_ec_ab.game_mode_id = 105;
    naval_ec_ab.tag = Some("naval_ec_ab_ship_arcade");
    naval_ec_ab.allowed_craft_min_mrank = &[(UnitClass::Ship, MIN_MRANK_NAVAL_EC)];
    naval_ec_ab.min_queue_mrank = Some(MIN_MRANK_NAVAL_EC);
    naval_ec_ab.missions = NAVAL_EC_MISSIONS;
    modes.push(naval_ec_ab);

    let mut naval_ec_rb = modes[5].clone();
    naval_ec_rb.game_mode_id = 106;
    naval_ec_rb.tag = Some("naval_ec_rb_ship_realistic");
    naval_ec_rb.allowed_craft_min_mrank = &[(UnitClass::Ship, MIN_MRANK_NAVAL_EC)];
    naval_ec_rb.min_queue_mrank = Some(MIN_MRANK_NAVAL_EC);
    naval_ec_rb.missions = NAVAL_EC_MISSIONS;
    modes.push(naval_ec_rb);

    // Simulator battles.
    let simulator = |id: u32,
                     name: &'static str,
                     economic_name: &'static str,
                     loc_name: &'static str,
                     required: UnitClass,
                     allowed: &'static [UnitClass],
                     missions: MissionSelection| GameModeDeclaration {
        game_mode_id: id,
        name,
        tag: None,
        economic_name,
        loc_name,
        difficulty: ModeDifficulty::Simulator,
        display_type: DisplayType::Regular,
        chapter: Some("simulation_battles"),
        multi_slot: None,
        allow_bot_aircraft_loadouts: None,
        min_mrank_for_night_battles: None,
        min_mrank_for_small_teams_battles: None,
        min_crafts_to_play: None,
        allowed_craft_min_mrank: &[],
        team_size_override: None,
        min_queue_mrank: None,
        environment_override: None,
        is_small_teams: false,
        required_class: required,
        allowed_classes: allowed,
        missions,
    };
    modes.push(simulator(
        11,
        "air_simulation_timeDelay_battles",
        "air_simulation_timeDelay_battles",
        "missions/air_simulation_timeDelay_battles",
        UnitClass::Aircraft,
        AIR_CLASSES,
        AIR_BATTLE_MISSIONS,
    ));
    modes.push(simulator(
        12,
        "tank_random_battles_simulation",
        "tank_event_in_random_battles_simulation",
        "missions/tank_event_in_random_battles_simulator",
        UnitClass::Tank,
        GROUND_CLASSES,
        GROUND_BATTLE_MISSIONS,
    ));
    modes.push(simulator(
        13,
        "ship_event_simulator",
        "ship_event_simulator",
        "missions/ship_event_simulator",
        UnitClass::Ship,
        NAVAL_CLASSES,
        NAVAL_BATTLE_MISSIONS,
    ));

    // PvE battles.
    let pve = |id: u32,
               name: &'static str,
               economic_name: &'static str,
               loc_name: &'static str,
               required: UnitClass,
               allowed: &'static [UnitClass],
               missions: MissionSelection| GameModeDeclaration {
        game_mode_id: id,
        name,
        tag: None,
        economic_name,
        loc_name,
        difficulty: ModeDifficulty::Arcade,
        display_type: DisplayType::PveBattle,
        chapter: None,
        multi_slot: None,
        allow_bot_aircraft_loadouts: None,
        min_mrank_for_night_battles: None,
        min_mrank_for_small_teams_battles: None,
        min_crafts_to_play: None,
        allowed_craft_min_mrank: &[],
        team_size_override: None,
        min_queue_mrank: None,
        environment_override: None,
        is_small_teams: false,
        required_class: required,
        allowed_classes: allowed,
        missions,
    };
    modes.push(pve(
        21,
        "air_assault_pve",
        "air_assault_pve",
        "chapters/assault",
        UnitClass::Aircraft,
        AIR_CLASSES,
        MissionSelection {
            categories: &["pve"],
            require_allowed: &[UnitClass::Aircraft],
            include: Some(MissionPattern::EndsWithIgnoreCase("_survive_arcade_pve")),
            exclude: None,
            rank_by_airfield_layout: false,
        },
    ));
    modes.push(pve(
        22,
        "tank_assault_pve",
        "tank_assault_pve",
        "chapters/air_ground_PvE",
        UnitClass::Tank,
        &[UnitClass::Tank],
        MissionSelection {
            categories: &["pve"],
            require_allowed: &[],
            include: Some(MissionPattern::EndsWithIgnoreCase(
                "battle_for_survival_8_players_pve",
            )),
            exclude: None,
            rank_by_airfield_layout: false,
        },
    ));
    modes.push(pve(
        23,
        "helicopter_pve_arcade",
        "helicopter_pve_arcade",
        "missions/helicopter_event_arcade",
        UnitClass::Helicopter,
        &[UnitClass::Helicopter],
        MissionSelection {
            categories: &["air_h2m"],
            require_allowed: &[UnitClass::Helicopter],
            include: None,
            exclude: None,
            rank_by_airfield_layout: false,
        },
    ));

    // Special events.
    let mut great_war = ground.clone();
    great_war.game_mode_id = 31;
    great_war.name = "great_war_event";
    great_war.economic_name = "great_war_event";
    great_war.loc_name = "loading_bg/login_layer_the_great_war";
    great_war.difficulty = ModeDifficulty::Arcade;
    great_war.display_type = DisplayType::Regular;
    great_war.chapter = Some("special_events");
    great_war.allowed_classes = &[UnitClass::Tank, UnitClass::Aircraft];
    great_war.min_mrank_for_night_battles = None;
    great_war.missions = MissionSelection {
        categories: &["test"],
        require_allowed: &[UnitClass::Tank],
        include: Some(MissionPattern::StartsWithIgnoreCase("great_war_")),
        exclude: None,
        rank_by_airfield_layout: false,
    };
    modes.push(great_war);

    modes.sort_by_key(|mode| mode.game_mode_id);
    modes
}

fn check_catalogue(modes: &[GameModeDeclaration]) {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for mode in modes {
        assert!(ids.insert(mode.game_mode_id));
        assert!(names.insert((mode.name, mode.tag)));
    }
}

// ---------------------------------------------------------------------------------------
// Mission selection and air-realistic rank ranges
// ---------------------------------------------------------------------------------------

pub fn select_missions(
    selection: &MissionSelection,
    index: &MultiplayerMissions,
) -> Vec<MissionHeader> {
    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    for category in &index.categories {
        if !selection.categories.contains(&category.name.as_str()) {
            continue;
        }
        for name in &category.missions {
            if seen.contains(name) {
                continue;
            }
            let Some(mission) = index.missions.get(name) else {
                continue;
            };
            if matches_selection(selection, mission) {
                seen.insert(name.clone());
                chosen.push(mission.clone());
            }
        }
    }
    chosen
}

fn matches_selection(selection: &MissionSelection, mission: &MissionHeader) -> bool {
    if let Some(include) = selection.include {
        if !include.matches(&mission.name) {
            return false;
        }
    }
    if let Some(exclude) = selection.exclude {
        if exclude.matches(&mission.name) {
            return false;
        }
    }
    selection.require_allowed.iter().all(|unit_class| {
        mission
            .allowed_unit_types
            .get(unit_class.allowed_switch())
            .copied()
            == Some(true)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionRankRange {
    pub min_mrank: i32,
    pub max_mrank: i32,
}

#[derive(Debug, Clone, Default)]
pub struct MissionRotationRanks {
    pub by_mission: HashMap<String, Vec<MissionRankRange>>,
    pub max_mrank: i32,
}

pub fn air_realistic_mission_ranks(
    selected: &[MissionHeader],
    fixed_layout_max_mrank: i32,
) -> MissionRotationRanks {
    let historical: Vec<&MissionHeader> = selected
        .iter()
        .filter(|mission| {
            mission.path.starts_with(AIR_HISTORICAL_MISSION_FOLDER)
                && mission.airfield_layout_problem.is_none()
                && !mission
                    .loc_name
                    .as_deref()
                    .is_some_and(|loc| loc.split(';').any(|part| part == "missions/air_newbie"))
        })
        .collect();
    let top_rank_starts: Vec<i32> = historical
        .iter()
        .flat_map(|mission| {
            mission
                .airfield_layouts
                .iter()
                .filter(|layout| layout.tier == "top")
                .map(|layout| layout.min_mrank)
        })
        .collect();
    let Some(min_top) = top_rank_starts.iter().min().copied() else {
        return MissionRotationRanks::default();
    };
    let below_top_max = min_top - 1;
    let mut by_mission = HashMap::new();
    let mut max_mrank = 0;
    for mission in historical {
        let ranges: Vec<MissionRankRange> = if mission.airfield_layouts.is_empty() {
            vec![MissionRankRange {
                min_mrank: 0,
                max_mrank: fixed_layout_max_mrank.min(below_top_max),
            }]
        } else {
            mission
                .airfield_layouts
                .iter()
                .map(|layout| MissionRankRange {
                    min_mrank: layout.min_mrank,
                    max_mrank: if layout.tier == "top" {
                        layout.max_mrank
                    } else {
                        layout.max_mrank.min(below_top_max)
                    },
                })
                .collect()
        };
        let supported = merge_rank_ranges(ranges);
        let Some(last) = supported.last() else {
            continue;
        };
        max_mrank = max_mrank.max(last.max_mrank);
        by_mission.insert(mission.name.clone(), supported);
    }
    MissionRotationRanks {
        by_mission,
        max_mrank,
    }
}

fn merge_rank_ranges(ranges: Vec<MissionRankRange>) -> Vec<MissionRankRange> {
    let mut sorted: Vec<MissionRankRange> = ranges
        .into_iter()
        .filter(|range| range.min_mrank <= range.max_mrank)
        .collect();
    sorted.sort_by_key(|range| range.min_mrank);
    let mut merged: Vec<MissionRankRange> = Vec::new();
    for range in sorted {
        match merged.last_mut() {
            Some(previous) if range.min_mrank <= previous.max_mrank + 1 => {
                previous.max_mrank = previous.max_mrank.max(range.max_mrank);
            }
            _ => merged.push(range),
        }
    }
    merged
}

// ---------------------------------------------------------------------------------------
// Mode definitions
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct OfferedGameMode {
    pub declaration: GameModeDeclaration,
    pub missions: Vec<MissionHeader>,
    pub mission_ranks: Option<MissionRotationRanks>,
    pub definition: Value,
}

pub struct GameModes {
    countries: Vec<String>,
    by_id: HashMap<u32, OfferedGameMode>,
    by_name: HashMap<String, OfferedGameMode>,
    by_economic_name: HashMap<String, Vec<u32>>,
    order: Vec<u32>,
}

impl GameModes {
    pub fn new(
        missions: &MultiplayerMissions,
        countries: Vec<String>,
        fixed_air_realistic_max_mrank: i32,
        report: &mut dyn FnMut(&str),
    ) -> Self {
        let catalogue = game_mode_catalogue();
        check_catalogue(&catalogue);
        let mut by_id = HashMap::new();
        let mut by_name = HashMap::new();
        let mut by_economic_name: HashMap<String, Vec<u32>> = HashMap::new();
        let mut order = Vec::new();
        for mode in catalogue {
            let selected = select_missions(&mode.missions, missions);
            let display_name = mode.tag.unwrap_or(mode.name);
            let mission_ranks = if mode.missions.rank_by_airfield_layout {
                Some(air_realistic_mission_ranks(
                    &selected,
                    fixed_air_realistic_max_mrank,
                ))
            } else {
                None
            };
            if mission_ranks.is_some() {
                for mission in &selected {
                    if let Some(problem) = &mission.airfield_layout_problem {
                        report(&format!(
                            "game mode {display_name}: {} omitted: {problem}",
                            mission.name
                        ));
                    }
                }
            }
            let available: Vec<MissionHeader> = match &mission_ranks {
                Some(ranks) => selected
                    .into_iter()
                    .filter(|mission| ranks.by_mission.contains_key(&mission.name))
                    .collect(),
                None => selected,
            };
            if available.is_empty() {
                let reason = if mission_ranks.is_some() {
                    "no usable top-rank airfield layouts"
                } else {
                    "no missions in the game files"
                };
                report(&format!("game mode {display_name}: {reason}, left out"));
                continue;
            }
            let definition =
                build_mode_definition(&mode, &available, &countries, mission_ranks.as_ref());
            let offered = OfferedGameMode {
                declaration: mode.clone(),
                missions: available,
                mission_ranks,
                definition,
            };
            order.push(mode.game_mode_id);
            by_id.insert(mode.game_mode_id, offered);
            if mode.tag.is_none() {
                by_name.insert(mode.name.to_string(), by_id[&mode.game_mode_id].clone());
            }
            by_economic_name
                .entry(mode.economic_name.to_string())
                .or_default()
                .push(mode.game_mode_id);
        }
        report(&format!(
            "game modes: {} of {} offered",
            by_id.len(),
            game_mode_catalogue().len()
        ));
        Self {
            countries,
            by_id,
            by_name,
            by_economic_name,
            order,
        }
    }

    pub fn ids(&self) -> Vec<u32> {
        self.order.clone()
    }

    pub fn countries(&self) -> &[String] {
        &self.countries
    }

    pub fn by_id(&self, id: u32) -> Option<&OfferedGameMode> {
        self.by_id.get(&id)
    }

    pub fn by_name(&self, name: &str) -> Option<&OfferedGameMode> {
        self.by_name.get(name)
    }

    pub fn by_economic_name(&self, name: &str) -> Vec<&OfferedGameMode> {
        self.by_economic_name
            .get(name)
            .map(|ids| ids.iter().filter_map(|id| self.by_id.get(id)).collect())
            .unwrap_or_default()
    }

    /// Definitions of the known ids among those asked for, in the order asked.
    pub fn definitions(&self, ids: &[u32]) -> Vec<Value> {
        ids.iter()
            .filter_map(|id| self.by_id.get(id))
            .map(|offered| offered.definition.clone())
            .collect()
    }
}

fn build_mode_definition(
    mode: &GameModeDeclaration,
    missions: &[MissionHeader],
    countries: &[String],
    mission_ranks: Option<&MissionRotationRanks>,
) -> Value {
    let min_team_size = mode.team_size_override.map(|(min, _)| min).unwrap_or(1);
    let max_team_size = mode
        .team_size_override
        .map(|(_, max)| max)
        .unwrap_or_else(|| team_size(mode, missions));
    let allowed_crafts: Vec<Value> = mode
        .allowed_classes
        .iter()
        .map(|unit_class| {
            let min = mode
                .allowed_craft_min_mrank
                .iter()
                .find(|(class, _)| class == unit_class)
                .map(|(_, min)| *min);
            match min {
                Some(min) => json!({
                    "class": unit_class.as_str(),
                    "mranks": { "min": min },
                }),
                None => json!({ "class": unit_class.as_str() }),
            }
        })
        .collect();
    let team = json!({
        "countries": countries,
        "allowedCrafts": allowed_crafts,
        "requiredCrafts": [{ "class": mode.required_class.as_str() }],
        "minTeamSize": min_team_size,
        "maxTeamSize": max_team_size,
    });
    let mut missions_list = Map::new();
    for mission in missions {
        let ranges = mission_ranks.and_then(|ranks| ranks.by_mission.get(&mission.name));
        let entry = match ranges {
            Some(ranges) if ranges.len() == 1 => {
                json!({ "enableIf": ranges[0] })
            }
            _ => json!({}),
        };
        missions_list.insert(mission.name.clone(), entry);
    }
    let mission_decl = json!({
        "difficulty": mode.difficulty.mission_name(),
        "maxRespawns": SINGLE_SPAWN,
        "missions_list": missions_list,
    });
    let mut definition = Map::new();
    definition.insert("gameModeId".to_string(), json!(mode.game_mode_id));
    definition.insert("name".to_string(), json!(mode.name));
    definition.insert("tag".to_string(), json!(mode.tag.unwrap_or("")));
    definition.insert("economicName".to_string(), json!(mode.economic_name));
    definition.insert("loc_name".to_string(), json!(mode.loc_name));
    definition.insert(
        "difficulty".to_string(),
        json!(mode.difficulty.matching_name()),
    );
    definition.insert("rankCalcMode".to_string(), json!("maximum"));
    definition.insert("displayType".to_string(), json!(mode.display_type.as_str()));
    definition.insert(
        "multiSlot".to_string(),
        json!(mode.multi_slot.unwrap_or(true)),
    );
    definition.insert("minTeamSize".to_string(), json!(min_team_size));
    if let Some(chapter) = mode.chapter {
        definition.insert("chapter".to_string(), json!(chapter));
    }
    if let Some(min_crafts) = mode.min_crafts_to_play {
        definition.insert("minCraftsToPlay".to_string(), json!(min_crafts));
    }
    if let Some(min_mrank) = mode.min_mrank_for_night_battles {
        definition.insert("minMRankForNightBattles".to_string(), json!(min_mrank));
    }
    if let Some(min_mrank) = mode.min_mrank_for_small_teams_battles {
        definition.insert("minMRankForSmallTeamsBattles".to_string(), json!(min_mrank));
    }
    definition.insert("visible".to_string(), json!(true));
    definition.insert("disabled".to_string(), json!(false));
    definition.insert("teamA".to_string(), team.clone());
    definition.insert("teamB".to_string(), team);
    let mut mission_decl = mission_decl;
    if mode.multi_slot == Some(false) {
        if let Some(object) = mission_decl.as_object_mut() {
            object.insert("maxRespawns".to_string(), json!(SINGLE_SPAWN));
        }
    } else if let Some(object) = mission_decl.as_object_mut() {
        object.remove("maxRespawns");
    }
    definition.insert("mission_decl".to_string(), mission_decl);
    Value::Object(definition)
}

fn team_size(_mode: &GameModeDeclaration, missions: &[MissionHeader]) -> usize {
    let mut sizes: Vec<usize> = Vec::new();
    for mission in missions {
        let mut sides = Vec::new();
        if mission.player_slots_team_a > 0 {
            sides.push(mission.player_slots_team_a);
        }
        if mission.player_slots_team_b > 0 {
            sides.push(mission.player_slots_team_b);
        }
        if !sides.is_empty() {
            sizes.push(*sides.iter().min().expect("non-empty"));
        }
    }
    if sizes.is_empty() {
        return 1;
    }
    *sizes.iter().min().expect("non-empty")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameFiles;

    #[test]
    fn the_catalogue_has_unique_ids() {
        let modes = game_mode_catalogue();
        assert_eq!(modes.len(), 19);
        check_catalogue(&modes);
    }

    #[test]
    fn rank_ranges_merge_adjacent_bounds() {
        let merged = merge_rank_ranges(vec![
            MissionRankRange {
                min_mrank: 5,
                max_mrank: 8,
            },
            MissionRankRange {
                min_mrank: 0,
                max_mrank: 4,
            },
            MissionRankRange {
                min_mrank: 9,
                max_mrank: 3,
            },
        ]);
        assert_eq!(
            merged,
            [MissionRankRange {
                min_mrank: 0,
                max_mrank: 8
            }]
        );
    }

    #[test]
    fn the_real_pack_gives_modes_with_definitions() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let game = GameFiles::new(Some(folder.into()));
        let missions = crate::datasets::load_multiplayer_missions(&game).unwrap();
        assert!(missions.missions.len() > 100);
        let countries = crate::datasets::load_shop_countries(&game).unwrap();
        assert!(countries.contains(&"country_usa".to_string()));
        let mut lines = Vec::new();
        let modes = GameModes::new(&missions, countries, 17, &mut |line| {
            lines.push(line.to_string())
        });
        assert!(modes.ids().len() >= 10, "{lines:?}");
        let air_rb = modes.by_id(2).expect("air realistic");
        assert_eq!(air_rb.definition["name"], "air_realistic");
        assert_eq!(air_rb.definition["difficulty"], "realistic");
        assert_eq!(air_rb.definition["multiSlot"], false);
        assert_eq!(air_rb.definition["mission_decl"]["difficulty"], "realistic");
        assert!(air_rb.definition["mission_decl"]["missions_list"]
            .as_object()
            .is_some_and(|list| !list.is_empty()));
        let ground = modes.by_id(4).expect("ground realistic");
        assert_eq!(
            ground.definition["teamA"]["requiredCrafts"][0]["class"],
            "tank"
        );
        let definitions = modes.definitions(&[2, 9999, 1]);
        assert_eq!(definitions.len(), 2);
        assert_eq!(definitions[0]["gameModeId"], 2);
    }
}
