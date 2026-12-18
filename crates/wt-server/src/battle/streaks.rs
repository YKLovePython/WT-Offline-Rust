//! Battle awards ("streaks", char.vromfs.bin config/unlocks.blk, dataset battle-streaks).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-streaks.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use crate::battle::economy::{economy_difficulty, BattleEconomy, ExpEvent};
use crate::battle::ranks::vehicle_mrank;
use crate::battle::report::{
    BattleLife, BattleOutcomeKind, BattleReport, FeedKill, ReportedCombatEvent, ScoreboardPlayer,
};
use crate::battle::round_js;
use crate::battle::session_store::BattleSession;
use crate::datasets::{
    CatalogueVehicle, EconomyDifficulty, StreakCondition, StreakDefinition, StreakParams,
    StreakValue,
};
use crate::game_modes::UnitClass;

#[derive(Debug, Clone, Default)]
pub struct StreakFacts {
    pub events: Vec<ReportedCombatEvent>,
    pub lives: Vec<BattleLife>,
    pub feed: Vec<FeedKill>,
    pub nuclear_strikes: Vec<f64>,
    pub local_player_id: i32,
    pub local_team: i32,
    pub players: Option<Vec<ScoreboardPlayer>>,
    pub outcome: Option<BattleOutcomeKind>,
    pub session_end: f64,
}

impl StreakFacts {
    pub fn from_report(report: &BattleReport) -> Self {
        Self {
            events: report.events.clone(),
            lives: report.lives.clone(),
            feed: report.feed.clone(),
            nuclear_strikes: report.nuclear_strikes.clone(),
            local_player_id: report.local_player_id,
            local_team: report.local_team,
            players: Some(report.players.clone()),
            outcome: Some(report.outcome),
            session_end: report.session_end,
        }
    }
}

pub struct StreakContext<'a> {
    pub difficulty: EconomyDifficulty,
    /// The mission's ediff (unit type x 3 + difficulty), which conditions "missionType" list.
    pub ediff: i32,
    pub mission_name: &'a str,
    /// wpcost.blk unitClass of a vehicle.
    pub class_of: &'a dyn Fn(&str) -> Option<String>,
    /// Battle rating of a vehicle in this battle's mode.
    pub battle_rating_of: &'a dyn Fn(&str) -> Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AwardedStreak {
    pub id: String,
    /// A hidden award: not shown or logged, only judged for wagers that name it.
    pub hidden: bool,
    /// Stage of a multi-stage award (0 = the first), `None` for a single-stage one.
    pub stage: Option<i32>,
    /// The number the award text shows (%d): the stage's count.
    pub stage_param: f64,
    pub time: f64,
    pub wp: i64,
    pub exp: i64,
    /// Unique within the battle: id and occurrence.
    pub key: String,
}

fn difficulty_index(difficulty: EconomyDifficulty) -> usize {
    match difficulty {
        EconomyDifficulty::Arcade => 0,
        EconomyDifficulty::Historical => 1,
        EconomyDifficulty::Simulation => 2,
    }
}

const MUL_NAMES: [&str; 3] = ["mulArcade", "mulRealistic", "mulHardcore"];
const BR_EPSILON: f64 = 0.001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Air,
    Ground,
    Naval,
    Human,
}

fn group_of(exp_class: &str) -> Option<Group> {
    Some(match exp_class {
        "exp_fighter" | "exp_bomber" | "exp_assault" | "exp_helicopter" => Group::Air,
        "exp_tank" | "exp_heavy_tank" | "exp_tank_destroyer" | "exp_SPAA" => Group::Ground,
        "exp_ship"
        | "exp_destroyer"
        | "exp_cruiser"
        | "exp_torpedo_boat"
        | "exp_gun_boat"
        | "exp_torpedo_gun_boat"
        | "exp_submarine_chaser"
        | "exp_naval_ferry_barge" => Group::Naval,
        "exp_human" => Group::Human,
        _ => return None,
    })
}

fn unit_type_classes(unit_type: &str) -> Option<&'static [&'static str]> {
    Some(match unit_type {
        "aircraft" => &["exp_fighter", "exp_bomber", "exp_assault"],
        "typeFighter" => &["exp_fighter"],
        "typeBomber" => &["exp_bomber"],
        "typeStormovik" => &["exp_assault"],
        "typeHelicopter" => &["exp_helicopter"],
        "tank" => &[
            "exp_tank",
            "exp_heavy_tank",
            "exp_tank_destroyer",
            "exp_SPAA",
        ],
        "ship" => &["exp_ship", "exp_destroyer", "exp_cruiser"],
        "boat" => &[
            "exp_torpedo_boat",
            "exp_gun_boat",
            "exp_torpedo_gun_boat",
            "exp_submarine_chaser",
            "exp_naval_ferry_barge",
        ],
        "human" => &["exp_human"],
        _ => return None,
    })
}

fn matches_unit_type(exp_class: &str, unit_types: Option<&Vec<StreakValue>>) -> bool {
    unit_types.is_some_and(|types| {
        types.iter().any(|unit_type| {
            let name = unit_type.to_js_string();
            unit_type_classes(&name).is_some_and(|classes| classes.contains(&exp_class))
        })
    })
}

#[derive(Debug, Clone)]
struct Action {
    time: f64,
    unit: String,
    victim: String,
    victim_class: String,
    victim_is_player: bool,
}

struct Awarder<'a> {
    awarded: &'a mut Vec<AwardedStreak>,
    occurrences: &'a mut HashMap<String, u32>,
    diff: usize,
}

impl<'a> Awarder<'a> {
    fn award(&mut self, def: &StreakDefinition, time: f64, stage_param: f64, stage: Option<i32>) {
        let slot = self.occurrences.entry(def.id.clone()).or_insert(0);
        let occurrence = *slot;
        *slot += 1;
        let (wp, exp) = reward_of(def, stage, self.diff);
        self.awarded.push(AwardedStreak {
            id: def.id.clone(),
            hidden: def.hidden,
            stage,
            stage_param,
            time,
            wp,
            exp,
            key: format!("{}#{occurrence}", def.id),
        });
    }
}

fn number_param(p: &StreakParams, name: &str) -> Option<f64> {
    p.get(name)
        .and_then(|values| values.first())
        .and_then(StreakValue::as_number)
}

fn flag(p: &StreakParams, name: &str) -> bool {
    p.get(name)
        .and_then(|values| values.first())
        .and_then(StreakValue::as_bool)
        == Some(true)
}

fn is_supported_condition(condition: &StreakCondition) -> bool {
    matches!(
        condition.condition_type.as_str(),
        "online" | "playerPlatform" | "" | "offenderIsPlayerControlled"
    ) || matches!(
        condition.condition_type.as_str(),
        "targetIsPlayer"
            | "missionType"
            | "missionPostfix"
            | "targetType"
            | "offenderType"
            | "higherBR"
            | "sameUnitType"
    )
}

fn battle_condition_holds(condition: &StreakCondition, ctx: &StreakContext<'_>) -> bool {
    let p = &condition.params;
    match condition.condition_type.as_str() {
        "missionType" => p.get("missionType").is_some_and(|values| {
            values
                .iter()
                .any(|value| value.as_number() == Some(ctx.ediff as f64))
        }),
        "missionPostfix" => {
            let listed = p.get("postfix").is_some_and(|values| {
                values.iter().any(|value| {
                    let postfix = value.to_js_string();
                    ctx.mission_name.ends_with(&postfix)
                })
            });
            let allowed_off = p
                .get("allowed")
                .and_then(|values| values.first())
                .and_then(StreakValue::as_bool)
                == Some(false);
            if allowed_off {
                !listed
            } else {
                listed
            }
        }
        _ => true,
    }
}

fn action_condition_holds(
    condition: &StreakCondition,
    action: &Action,
    ctx: &StreakContext<'_>,
) -> bool {
    let p = &condition.params;
    match condition.condition_type.as_str() {
        "targetIsPlayer" => {
            if action.victim_is_player {
                p.get("includePlayers")
                    .and_then(|values| values.first())
                    .and_then(StreakValue::as_bool)
                    != Some(false)
            } else {
                p.get("includeAI")
                    .and_then(|values| values.first())
                    .and_then(StreakValue::as_bool)
                    == Some(true)
            }
        }
        "targetType" => matches_unit_type(&action.victim_class, p.get("unitType")),
        "offenderType" => {
            let offender_class = (ctx.class_of)(&action.unit).unwrap_or_default();
            matches_unit_type(&offender_class, p.get("unitType"))
        }
        "sameUnitType" => {
            let victim_group = group_of(&action.victim_class);
            let offender_class = (ctx.class_of)(&action.unit).unwrap_or_default();
            victim_group.is_some() && victim_group == group_of(&offender_class)
        }
        "higherBR" => {
            let own = (ctx.battle_rating_of)(&action.unit);
            let victim = (ctx.battle_rating_of)(&action.victim);
            let (Some(own), Some(victim)) = (own, victim) else {
                return false;
            };
            let diff = victim - own;
            let min = number_param(p, "diffBR").unwrap_or(0.0);
            let max = number_param(p, "diffBRMax");
            diff >= min - BR_EPSILON && max.is_none_or(|max| diff <= max + BR_EPSILON)
        }
        _ => true,
    }
}

const MISSION_UNIT_TYPES: [&[&str]; 4] = [
    &["aircraft"],
    &["tank"],
    &["ship", "boat"],
    &["typeHelicopter"],
];

fn best_condition_holds(condition: &StreakCondition, ctx: &StreakContext<'_>) -> bool {
    match condition.condition_type.as_str() {
        "targetIsPlayer" => true,
        "targetType" => condition
            .params
            .get("unitType")
            .is_none_or(|values| values.iter().all(|value| value.to_js_string() == "human")),
        "offenderType" => {
            let group = (ctx.ediff / 3).max(0) as usize;
            let mission_types = MISSION_UNIT_TYPES.get(group).copied().unwrap_or(&[]);
            condition.params.get("unitType").is_some_and(|values| {
                values.iter().any(|value| {
                    let name = value.to_js_string();
                    mission_types.contains(&name.as_str())
                })
            })
        }
        "higherBR" | "sameUnitType" => false,
        _ => true,
    }
}

fn is_ground_target(action: &Action, p: &StreakParams) -> bool {
    let group = group_of(&action.victim_class);
    if flag(p, "isShip") {
        return group == Some(Group::Naval);
    }
    group == Some(Group::Ground) || (group == Some(Group::Human) && flag(p, "includeHumans"))
}

fn delay_of(p: &StreakParams, diff: usize) -> f64 {
    let values: Vec<f64> = p
        .get("delay")
        .map(|values| values.iter().filter_map(StreakValue::as_number).collect())
        .unwrap_or_default();
    values
        .get(diff)
        .or_else(|| values.first())
        .copied()
        .unwrap_or(0.0)
}

fn mul_of(p: &StreakParams, diff: usize) -> f64 {
    number_param(p, MUL_NAMES[diff]).unwrap_or(1.0)
}

fn num_of(def: &StreakDefinition) -> f64 {
    def.mode
        .as_ref()
        .and_then(|mode| number_param(&mode.params, "num"))
        .unwrap_or(1.0)
}

pub fn evaluate_streaks(
    definitions: &[StreakDefinition],
    facts: &StreakFacts,
    ctx: &StreakContext<'_>,
) -> Vec<AwardedStreak> {
    let diff = difficulty_index(ctx.difficulty);
    let mut awarded = Vec::new();
    let mut occurrences = HashMap::new();
    {
        let mut awarder = Awarder {
            awarded: &mut awarded,
            occurrences: &mut occurrences,
            diff,
        };
        let deaths: Vec<f64> = facts
            .lives
            .iter()
            .filter(|life| life.died)
            .map(|life| life.end)
            .collect();
        let kills = actions(&facts.events, |event| {
            is_kill_code(event.fact.code) && !event.fact.friendly
        });
        let assists = actions(&facts.events, |event| {
            event.fact.code == ExpEvent::ASSIST && !event.fact.friendly
        });
        let captures: Vec<f64> = facts
            .events
            .iter()
            .filter(|event| event.fact.code == ExpEvent::CAPTURE_ZONE)
            .map(|event| event.time)
            .collect();
        let mut deferred: Vec<&StreakDefinition> = Vec::new();

        for def in definitions {
            let Some(mode) = &def.mode else {
                continue;
            };
            if !mode.conditions.iter().all(is_supported_condition) {
                continue;
            }
            if def.after_flight && facts.players.is_none() {
                continue;
            }
            if !mode
                .conditions
                .iter()
                .all(|condition| battle_condition_holds(condition, ctx))
            {
                continue;
            }
            let p = &mode.params;
            let action_holds = |action: &Action| {
                mode.conditions
                    .iter()
                    .all(|condition| action_condition_holds(condition, action, ctx))
            };
            match mode.mode_type.as_str() {
                "killedPlayersTimed" => {
                    let list: Vec<Action> = kills
                        .iter()
                        .filter(|action| action.victim_is_player && action_holds(action))
                        .cloned()
                        .collect();
                    chain_awards(def, &list, delay_of(p, diff), &mut awarder);
                }
                "killedGroundTimed" => {
                    let list: Vec<Action> = kills
                        .iter()
                        .filter(|action| {
                            !action.victim_is_player
                                && is_ground_target(action, p)
                                && action_holds(action)
                        })
                        .cloned()
                        .collect();
                    chain_awards(def, &list, delay_of(p, diff), &mut awarder);
                }
                "killedPlayers" => {
                    let times: Vec<f64> = kills
                        .iter()
                        .filter(|action| action.victim_is_player && action_holds(action))
                        .map(|action| action.time)
                        .collect();
                    count_awards(
                        def,
                        &times,
                        mul_of(p, diff),
                        flag(p, "inRow"),
                        &deaths,
                        &mut awarder,
                    );
                }
                "assistUnits" | "assistPlayers" => {
                    let times: Vec<f64> = assists
                        .iter()
                        .filter(|action| action.victim_is_player && action_holds(action))
                        .map(|action| action.time)
                        .collect();
                    count_awards(def, &times, 1.0, flag(p, "inRow"), &deaths, &mut awarder);
                }
                "assistAir" => {
                    let times: Vec<f64> = assists
                        .iter()
                        .filter(|action| {
                            group_of(&action.victim_class) == Some(Group::Air)
                                && action_holds(action)
                        })
                        .map(|action| action.time)
                        .collect();
                    count_awards(
                        def,
                        &times,
                        mul_of(p, diff),
                        flag(p, "inRow"),
                        &deaths,
                        &mut awarder,
                    );
                }
                "captures" => {
                    count_awards(def, &captures, 1.0, flag(p, "inRow"), &deaths, &mut awarder);
                }
                "missionsWon" => {
                    if facts.outcome == Some(BattleOutcomeKind::Win) {
                        awarder.award(def, facts.session_end, 1.0, None);
                    }
                }
                "killStreakNuclearSuccess" => {
                    for time in &facts.nuclear_strikes {
                        awarder.award(def, *time, 1.0, None);
                    }
                }
                "firstKill" => {
                    if let Some(first) = facts
                        .feed
                        .iter()
                        .find(|kill| kill.killer_team != kill.victim_team)
                    {
                        if first.killer == facts.local_player_id {
                            awarder.award(def, first.time, 1.0, None);
                        }
                    }
                }
                "killLastOffender" | "killLastTeamOffender" => {
                    avenge_awards(
                        def,
                        facts,
                        mode.mode_type == "killLastOffender",
                        &mut awarder,
                    );
                }
                "killedAirBest" | "killedGroundBest" | "killedPlayersBest" | "assistAirBest" => {
                    if let Some(players) = &facts.players {
                        if mode
                            .conditions
                            .iter()
                            .all(|condition| best_condition_holds(condition, ctx))
                        {
                            best_award(def, facts, players, diff, &mut awarder);
                        }
                    }
                }
                "unlocks" => deferred.push(def),
                _ => {}
            }
        }
        for def in deferred {
            let listed: Vec<String> = def
                .mode
                .as_ref()
                .and_then(|mode| mode.params.get("unlock"))
                .map(|values| values.iter().map(StreakValue::to_js_string).collect())
                .unwrap_or_default();
            let earned = listed
                .iter()
                .filter(|id| awarder.occurrences.contains_key(id.as_str()))
                .count();
            let num = def
                .mode
                .as_ref()
                .and_then(|mode| number_param(&mode.params, "num"))
                .unwrap_or(listed.len() as f64);
            if !listed.is_empty() && earned as f64 >= num {
                awarder.award(def, facts.session_end, 1.0, None);
            }
        }
    }
    awarded.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    awarded
}

fn is_kill_code(code: i32) -> bool {
    code == ExpEvent::KILL || code == ExpEvent::KILL_GROUND || code == ExpEvent::KILL_HUMAN
}

fn actions(
    events: &[ReportedCombatEvent],
    keep: impl Fn(&ReportedCombatEvent) -> bool,
) -> Vec<Action> {
    let mut list: Vec<Action> = events
        .iter()
        .filter(|event| keep(event))
        .map(|event| Action {
            time: event.time,
            unit: event.unit.clone(),
            victim: event.victim.clone(),
            victim_class: event.fact.exp_class.clone(),
            victim_is_player: event.fact.victim_is_player,
        })
        .collect();
    list.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list
}

fn chain_awards(def: &StreakDefinition, list: &[Action], delay: f64, awarder: &mut Awarder<'_>) {
    let mut length = 0i64;
    let mut last = f64::NEG_INFINITY;
    for action in list {
        length = if action.time - last <= delay {
            length + 1
        } else {
            1
        };
        last = action.time;
        stage_award(def, length as f64, action.time, awarder);
    }
}

fn count_awards(
    def: &StreakDefinition,
    times: &[f64],
    mul: f64,
    in_row: bool,
    deaths: &[f64],
    awarder: &mut Awarder<'_>,
) {
    let mut count = 0.0f64;
    let mut death_index = 0usize;
    for time in times {
        if in_row {
            while death_index < deaths.len() && deaths[death_index] <= *time {
                death_index += 1;
                count = 0.0;
            }
        }
        let before = count;
        count += mul;
        if def.multi_stage {
            let start = before.floor() as i64 + 1;
            let end = count.floor() as i64;
            let mut reached = start;
            while reached <= end {
                stage_award(def, reached as f64, *time, awarder);
                reached += 1;
            }
        } else {
            let num = num_of(def);
            if num > 0.0 && (count / num).floor() > (before / num).floor() {
                awarder.award(def, *time, num, None);
            }
        }
    }
}

fn stage_award(def: &StreakDefinition, count: f64, time: f64, awarder: &mut Awarder<'_>) {
    if def.multi_stage {
        let first = def.stage.as_ref().map(|stage| stage.param).unwrap_or(1.0);
        if count >= first {
            let stage = (count - first) as i32;
            awarder.award(def, time, count, Some(stage));
        }
        return;
    }
    let num = num_of(def);
    if num > 0.0 && count == num {
        awarder.award(def, time, num, None);
    }
}

fn avenge_awards(
    def: &StreakDefinition,
    facts: &StreakFacts,
    self_kill: bool,
    awarder: &mut Awarder<'_>,
) {
    let mut offender: Option<i32> = None;
    for kill in &facts.feed {
        if kill.killer == facts.local_player_id
            && kill.victim_team != facts.local_team
            && offender.is_some()
            && kill.victim == offender.expect("checked")
        {
            stage_award(def, 1.0, kill.time, awarder);
            offender = None;
            continue;
        }
        let victim_is_ours = if self_kill {
            kill.victim == facts.local_player_id
        } else {
            kill.victim_team == facts.local_team && kill.victim != facts.local_player_id
        };
        if victim_is_ours && kill.killer_team != facts.local_team && kill.killer >= 0 {
            offender = Some(kill.killer);
        }
    }
}

fn best_value_of(def: &StreakDefinition, player: &ScoreboardPlayer) -> i32 {
    let Some(mode) = &def.mode else {
        return 0;
    };
    let ai_only = mode.conditions.iter().any(|condition| {
        condition.condition_type == "targetIsPlayer"
            && condition
                .params
                .get("includePlayers")
                .and_then(|values| values.first())
                .and_then(StreakValue::as_bool)
                == Some(false)
    });
    let humans = flag(&mode.params, "includeHumans");
    match mode.mode_type.as_str() {
        "killedAirBest" => {
            if ai_only {
                player.ai_kills
            } else {
                player.kills
            }
        }
        "killedGroundBest" => {
            if humans {
                player.human_kills
            } else if flag(&mode.params, "isShip") {
                if ai_only {
                    player.ai_naval_kills
                } else {
                    player.naval_kills
                }
            } else if ai_only {
                player.ai_ground_kills
            } else {
                player.ground_kills
            }
        }
        "killedPlayersBest" => {
            if humans {
                player.human_kills
            } else {
                player.kills + player.ground_kills + player.naval_kills + player.human_kills
            }
        }
        _ => player.assists,
    }
}

fn best_award(
    def: &StreakDefinition,
    facts: &StreakFacts,
    players: &[ScoreboardPlayer],
    diff: usize,
    awarder: &mut Awarder<'_>,
) {
    let Some(mode) = &def.mode else {
        return;
    };
    let p = &mode.params;
    let mul = mul_of(p, diff);
    let no_deaths = flag(p, "noDeaths");
    let candidates: Vec<&ScoreboardPlayer> = players
        .iter()
        .filter(|player| !no_deaths || player.deaths == 0)
        .collect();
    let mut best: Option<&ScoreboardPlayer> = None;
    for player in candidates {
        let value = best_value_of(def, player);
        let best_value = best.map(|best| best_value_of(def, best)).unwrap_or(-1);
        if value > best_value
            || (value == best_value && best.is_some_and(|best| player.score > best.score))
        {
            best = Some(player);
        }
    }
    let Some(best) = best else {
        return;
    };
    if best.id != facts.local_player_id {
        return;
    }
    let value = best_value_of(def, best) as f64 * mul;
    if value <= 0.0 {
        return;
    }
    if let Some(min_val) = number_param(p, "minVal") {
        if value < min_val {
            return;
        }
    }
    if let Some(max_val) = number_param(p, "maxVal") {
        if value > max_val {
            return;
        }
    }
    awarder.award(def, facts.session_end, 1.0, None);
}

fn reward_of(def: &StreakDefinition, stage: Option<i32>, diff: usize) -> (i64, i64) {
    let Some(stage) = stage else {
        return (round_js(def.wp[diff]), round_js(def.exp[diff]));
    };
    if stage == 0 {
        if let Some(first) = &def.stage {
            return (round_js(first.wp[diff]), round_js(first.exp[diff]));
        }
    }
    (
        round_js(def.wp_a[diff] + def.wp_b[diff] * stage as f64),
        round_js(def.exp_a[diff] + def.exp_b[diff] * stage as f64),
    )
}

const EDIFF_BASE: fn(UnitClass) -> i32 = |class| match class {
    UnitClass::Aircraft => 0,
    UnitClass::Tank => 3,
    UnitClass::Ship => 6,
    UnitClass::Helicopter => 9,
};

/// The battle awards of the game data, bound to the vehicles they are judged on.
pub struct BattleStreaks {
    definitions: Vec<StreakDefinition>,
    vehicles: HashMap<String, CatalogueVehicle>,
}

impl BattleStreaks {
    pub fn new(definitions: Vec<StreakDefinition>, vehicles: Vec<CatalogueVehicle>) -> Self {
        Self {
            definitions,
            vehicles: vehicles
                .into_iter()
                .map(|vehicle| (vehicle.name.clone(), vehicle))
                .collect(),
        }
    }

    pub fn evaluate(
        &self,
        facts: &StreakFacts,
        session: &BattleSession,
        economy: &BattleEconomy,
    ) -> Vec<AwardedStreak> {
        let difficulty = economy_difficulty(session.difficulty);
        let ediff = EDIFF_BASE(session.required_class) + difficulty_index(difficulty) as i32;
        let class_of = |vehicle: &str| economy.vehicle(vehicle).map(|v| v.unit_class.clone());
        let battle_rating_of = |vehicle: &str| {
            self.vehicles.get(vehicle).map(|known| {
                vehicle_mrank(known, session.difficulty, session.required_class) as f64 / 3.0 + 1.0
            })
        };
        let ctx = StreakContext {
            difficulty,
            ediff,
            mission_name: &session.mission_name,
            class_of: &class_of,
            battle_rating_of: &battle_rating_of,
        };
        evaluate_streaks(&self.definitions, facts, &ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::economy::CombatEventFact;
    use crate::battle::report::BattleOutcomeKind;
    use crate::datasets::StreakMode;

    fn mode(
        mode_type: &str,
        params: &[(&str, Vec<StreakValue>)],
        conditions: Vec<StreakCondition>,
    ) -> StreakMode {
        StreakMode {
            mode_type: mode_type.to_string(),
            params: params
                .iter()
                .map(|(name, values)| (name.to_string(), values.clone()))
                .collect(),
            conditions,
        }
    }

    fn definition(id: &str, mode: StreakMode, multi_stage: bool) -> StreakDefinition {
        StreakDefinition {
            id: id.to_string(),
            hidden: false,
            after_flight: false,
            multi_stage,
            wp: [100.0, 150.0, 200.0],
            exp: [10.0, 15.0, 20.0],
            stage: None,
            wp_a: [0.0; 3],
            wp_b: [0.0; 3],
            exp_a: [0.0; 3],
            exp_b: [0.0; 3],
            mode: Some(mode),
        }
    }

    fn kill_event(time: f64, victim_is_player: bool) -> ReportedCombatEvent {
        ReportedCombatEvent {
            time,
            unit: "v".to_string(),
            victim: "enemy".to_string(),
            modifier: String::new(),
            fact: CombatEventFact {
                code: ExpEvent::KILL,
                exp_class: "exp_fighter".to_string(),
                victim_is_player,
                friendly: false,
                damage: 0,
            },
        }
    }

    fn context<'a>(
        class_of: &'a dyn Fn(&str) -> Option<String>,
        battle_rating_of: &'a dyn Fn(&str) -> Option<f64>,
    ) -> StreakContext<'a> {
        StreakContext {
            difficulty: EconomyDifficulty::Historical,
            ediff: 1,
            mission_name: "mission_test",
            class_of,
            battle_rating_of,
        }
    }

    #[test]
    fn player_kill_awards_count_kills_and_reset_in_row_on_death() {
        let target = StreakCondition {
            condition_type: "targetIsPlayer".to_string(),
            params: HashMap::from([("includePlayers".to_string(), vec![StreakValue::Bool(true)])]),
        };
        let def = definition(
            "kills2",
            mode(
                "killedPlayers",
                &[
                    ("num", vec![StreakValue::Number(2.0)]),
                    ("inRow", vec![StreakValue::Bool(true)]),
                ],
                vec![target],
            ),
            false,
        );
        let class_of = |_vehicle: &str| Some("exp_fighter".to_string());
        let rating = |_vehicle: &str| Some(1.0);
        let ctx = context(&class_of, &rating);
        // A death between the first and second kill resets the in-row count.
        let facts = StreakFacts {
            events: vec![
                kill_event(1.0, true),
                kill_event(2.0, true),
                kill_event(3.0, true),
            ],
            lives: vec![BattleLife {
                unit: "v".to_string(),
                start: 0.0,
                end: 1.5,
                died: true,
            }],
            session_end: 10.0,
            ..Default::default()
        };
        let awarded = evaluate_streaks(std::slice::from_ref(&def), &facts, &ctx);
        assert_eq!(awarded.len(), 1);
        assert_eq!(awarded[0].id, "kills2");
        assert_eq!(awarded[0].time, 3.0);
        assert_eq!(awarded[0].wp, 150);

        // Without the reset, two player kills by time 2 earn the award at t=2.
        let facts = StreakFacts {
            events: vec![kill_event(1.0, true), kill_event(2.0, true)],
            session_end: 10.0,
            ..Default::default()
        };
        let awarded = evaluate_streaks(&[def], &facts, &ctx);
        assert_eq!(awarded.len(), 1);
        assert_eq!(awarded[0].time, 2.0);
    }

    #[test]
    fn timed_kill_chains_give_one_award_per_stage_reached() {
        let def = definition(
            "multi",
            mode(
                "killedPlayersTimed",
                &[("delay", vec![StreakValue::Number(10.0)])],
                vec![],
            ),
            true,
        );
        let class_of = |_vehicle: &str| Some("exp_fighter".to_string());
        let rating = |_vehicle: &str| Some(1.0);
        let ctx = context(&class_of, &rating);
        let facts = StreakFacts {
            events: vec![
                kill_event(0.0, true),
                kill_event(5.0, true),
                kill_event(40.0, true),
            ],
            session_end: 50.0,
            ..Default::default()
        };
        let awarded = evaluate_streaks(&[def], &facts, &ctx);
        assert_eq!(awarded.len(), 3);
        assert_eq!(awarded[0].stage_param, 1.0);
        assert_eq!(awarded[1].stage_param, 2.0);
        assert_eq!(awarded[1].time, 5.0);
        assert_eq!(awarded[2].stage_param, 1.0);
        assert_eq!(awarded[2].time, 40.0);
    }

    #[test]
    fn missions_won_waits_for_the_battle_outcome() {
        let mut def = definition("win", mode("missionsWon", &[], vec![]), false);
        def.after_flight = true;
        let class_of = |_vehicle: &str| Some("exp_fighter".to_string());
        let rating = |_vehicle: &str| Some(1.0);
        let ctx = context(&class_of, &rating);
        let mut facts = StreakFacts {
            session_end: 100.0,
            players: Some(Vec::new()),
            outcome: Some(BattleOutcomeKind::Win),
            ..Default::default()
        };
        let awarded = evaluate_streaks(std::slice::from_ref(&def), &facts, &ctx);
        assert_eq!(awarded.len(), 1);
        assert_eq!(awarded[0].time, 100.0);
        facts.outcome = Some(BattleOutcomeKind::Lose);
        assert!(evaluate_streaks(&[def], &facts, &ctx).is_empty());
    }
}
