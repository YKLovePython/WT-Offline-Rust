//! Post-battle settlement (`cln_wto_finish_battle`).
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-settlement.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::BlkBlock;

use crate::battle::boosters::BattleBoosters;
use crate::battle::debriefing::{debriefing_table, UnlockRewards};
use crate::battle::economy::{economy_difficulty, BattleEconomy};
use crate::battle::items::{
    active_battle_boosters, active_wager, record_booster_uses, record_wager_battle, LogTarget,
};
use crate::battle::repair::{
    auto_repair_vehicles, damage_battle_vehicles, expenses_compensation, repair_mode,
};
use crate::battle::report::BattleReport;
use crate::battle::result_log::{
    append_battle_result_log, merge_earned_rp_items, BattleResultSummary,
};
use crate::battle::rewards::{compute_battle_rewards, RewardContext, VehicleRewards};
use crate::battle::rp_investment::{invest_battle_rp, RpContext, VehicleRp};
use crate::battle::session_store::BattleSession;
use crate::battle::streak_log::append_streak_logs;
use crate::battle::streaks::{AwardedStreak, BattleStreaks, StreakFacts};
use crate::battle::wager::{wager_battle, WagerBattleFacts};
use crate::crew::CrewSkillCatalogue;
use crate::items::ItemCatalogue;
use crate::modifications::{stock_and_refill_equipment, EquipmentCatalogue, ProfileEquipmentIndex};
use crate::profile::server_time_now;
use crate::profile_rules::{
    add_earned_skill_points_f64, add_free_research_points, add_silver_lions, balance_of,
    crew_id_for_vehicle_in_country, crew_mut, crew_vehicles_of_country,
    is_auto_refill_weapons_enabled, is_auto_repair_enabled, owns_modification, pay,
    remaining_premium_days, Price,
};
use crate::repair::RepairRules;
use crate::research::{ResearchEfficiency, ResearchRules};

/// Talisman modification name (`scripts/airinfo.nut shopIsModificationEnabled(unit, "premExpMul")`).
const TALISMAN: &str = "premExpMul";

pub struct BattleSettlementDeps<'a, 'd> {
    pub research: &'a ResearchRules<'d>,
    pub efficiency: &'a ResearchEfficiency<'d>,
    pub equipment: &'a EquipmentCatalogue,
    pub crew: &'a CrewSkillCatalogue,
    pub economy: &'a BattleEconomy,
    pub streaks: &'a BattleStreaks,
    pub items: &'a ItemCatalogue,
    pub repair: &'a RepairRules,
}

pub fn settle_battle(
    profile: &mut BlkBlock,
    report: &BattleReport,
    session: &BattleSession,
    deps: &BattleSettlementDeps<'_, '_>,
) {
    let difficulty = economy_difficulty(session.difficulty);
    let now = server_time_now();
    let log = LogTarget {
        time_sec: crate::profile::server_time_to_unix_seconds(now),
        room_id: session.room_id as i64,
    };
    let active_boosters = active_battle_boosters(profile, deps.items);
    let boosters = BattleBoosters::new(
        &active_boosters,
        report.session_start,
        report.session_end,
        &report.events,
    );
    let premium_account = remaining_premium_days(profile, now) > 0;
    let rewards = compute_battle_rewards(
        report,
        deps.economy,
        &RewardContext {
            difficulty,
            economic_name: &session.economic_name,
            premium_account,
            boosters: &boosters,
        },
        |vehicle| {
            deps.economy.is_premium_vehicle(vehicle)
                || owns_modification(profile, vehicle, TALISMAN)
        },
    );
    let all_streaks =
        deps.streaks
            .evaluate(&StreakFacts::from_report(report), session, deps.economy);
    let streaks: Vec<AwardedStreak> = all_streaks
        .iter()
        .filter(|streak| !streak.hidden)
        .cloned()
        .collect();
    let unlocks = UnlockRewards {
        count: streaks.len() as i64,
        wp: streaks.iter().map(|streak| streak.wp).sum(),
        exp: streaks.iter().map(|streak| streak.exp).sum(),
    };
    apply_net_silver_lions(profile, rewards.wp_total + unlocks.wp);
    if rewards.exp_free > 0 {
        add_free_research_points(profile, rewards.exp_free);
    }
    let crew_exp_mul = deps.economy.data.crew_exp_mul.get(difficulty);
    for vehicle in &rewards.vehicles {
        if vehicle.exp_total <= 0 {
            continue;
        }
        let Some(crew_id) =
            crew_id_for_vehicle_in_country(profile, &session.country, &vehicle.vehicle)
        else {
            continue;
        };
        if let Some(crew) = crew_mut(profile, crew_id) {
            add_earned_skill_points_f64(crew, vehicle.exp_total as f64 * crew_exp_mul);
        }
    }
    let weapon_refill_sl = refill_owned_equipment(profile, deps.equipment);
    let vehicle_rps: Vec<VehicleRp> = rewards.vehicles.iter().map(vehicle_rp_of).collect();
    let research = invest_battle_rp(
        profile,
        &vehicle_rps,
        &RpContext {
            country: session.country.clone(),
            required_class: session.required_class,
            difficulty,
            now_unix_sec: log.time_sec,
        },
        deps.research,
        deps.efficiency,
        deps.equipment,
        deps.crew,
    );
    record_booster_uses(profile, &boosters.uses(), log);
    let wager = active_wager(profile, deps.items);
    let wager_outcome = wager.as_ref().and_then(|active| {
        let lineup_ranks: Vec<i32> = crew_vehicles_of_country(profile, &session.country)
            .into_iter()
            .filter_map(|vehicle| deps.research.tech_tree.vehicle(&vehicle).map(|v| v.rank))
            .collect();
        let awards = count_by_id(&all_streaks);
        wager_battle(
            &active.wager,
            &active.state,
            &WagerBattleFacts {
                won: rewards.win,
                events: &report.events,
                awards: &awards,
                difficulty,
                mission_name: &session.mission_name,
                random_battle: session.random_battle,
                lineup_ranks: &lineup_ranks,
            },
        )
    });
    if let (Some(active), Some(outcome)) = (&wager, &wager_outcome) {
        record_wager_battle(profile, active, outcome, log);
    }
    let damages = damage_battle_vehicles(
        profile,
        report,
        repair_mode(session.difficulty),
        deps.repair,
        now,
    );
    let auto_repair = is_auto_repair_enabled(profile);
    let repairs = if auto_repair {
        auto_repair_vehicles(profile, &damages, deps.repair)
    } else {
        Vec::new()
    };
    let friendly_fire_penalty: i64 = rewards
        .events
        .iter()
        .map(|settled| {
            if settled.priced.row == crate::battle::economy::DebriefingRow::FriendlyKills {
                -settled.priced.wp
            } else {
                0
            }
        })
        .sum();
    let compensation = if premium_account && auto_repair && is_auto_refill_weapons_enabled(profile)
    {
        expenses_compensation(
            rewards.wp_total + unlocks.wp + friendly_fire_penalty,
            repairs.iter().map(|repair| repair.cost.max(0)).sum::<i64>() + weapon_refill_sl,
        )
    } else {
        0
    };
    if compensation > 0 {
        add_silver_lions(profile, compensation);
    }
    let debriefing = debriefing_table("wtoDebriefing", &rewards, &research, unlocks, compensation);
    append_streak_logs(profile, session.room_id as i64, &streaks);
    let affected_boosters: Vec<String> = boosters
        .applied()
        .into_iter()
        .map(|booster| booster.id)
        .collect();
    let affected_wagers = if wager.is_some() && wager_outcome.is_some() {
        wager
            .as_ref()
            .map(|active| active.id.clone())
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let summary = BattleResultSummary {
        country: if session.country.starts_with("country_") {
            session.country.clone()
        } else {
            format!("country_{}", session.country)
        },
        rewards,
        unlocks_wp: unlocks.wp,
        weapon_refill_sl,
        used_spares: report.used_spares.clone(),
        rp_items: merge_earned_rp_items(&research.rp_items),
        research_units: research.units.clone(),
        affected_boosters,
        affected_wagers,
        damages,
        auto_repair,
        repairs,
        compensation,
        debriefing,
    };
    append_battle_result_log(profile, session, &summary);
}

fn count_by_id(streaks: &[AwardedStreak]) -> HashMap<String, i64> {
    let mut counts = HashMap::new();
    for streak in streaks {
        *counts.entry(streak.id.clone()).or_insert(0) += 1;
    }
    counts
}

fn vehicle_rp_of(vehicle: &VehicleRewards) -> VehicleRp {
    let mut no_bonus_exp = 0;
    let mut prem_acc_exp = 0;
    let mut prem_mod_exp = 0;
    let mut booster_exp = 0;
    for (_, amounts) in &vehicle.rows {
        no_bonus_exp += amounts.no_bonus_exp;
        prem_acc_exp += amounts.prem_acc_exp;
        prem_mod_exp += amounts.prem_mod_exp;
        booster_exp += amounts.booster_exp;
    }
    VehicleRp {
        vehicle: vehicle.vehicle.clone(),
        no_bonus_exp,
        prem_acc_exp,
        prem_mod_exp,
        booster_exp,
        skill_bonus_exp: vehicle.skill_bonus_exp,
        total: vehicle.exp_total,
    }
}

fn apply_net_silver_lions(profile: &mut BlkBlock, net_delta: i64) {
    if net_delta > 0 {
        add_silver_lions(profile, net_delta);
    } else if net_delta < 0 {
        let deduction = balance_of(profile).silver_lions.min(-net_delta);
        if deduction > 0 {
            pay(
                profile,
                Price {
                    silver_lions: deduction,
                    golden_eagles: 0,
                },
            );
        }
    }
}

fn refill_owned_equipment(profile: &mut BlkBlock, catalogue: &EquipmentCatalogue) -> i64 {
    if !is_auto_refill_weapons_enabled(profile) {
        return 0;
    }
    let mut owned = crate::profile::owned_vehicles(profile);
    owned.sort();
    let mut index = ProfileEquipmentIndex::new(profile);
    let mut total_spent = 0;
    for vehicle in &owned {
        if let Some(equipment) = catalogue.vehicle(vehicle) {
            total_spent += stock_and_refill_equipment(&mut index, equipment, true);
        }
    }
    index.flush();
    total_spent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::matchmaker::{BattleMatchmaker, EnqueueBattleInput};
    use crate::battle::report::{parse_battle_report, without_support_planes_report};
    use crate::profile_rules::EULT_SESSION_RESULT;
    use std::collections::HashSet;
    use std::sync::Arc;
    use wt_blk::{empty_block, set_param, BlkBlock, BlkValue};

    fn report_payload(session_id: &str, vehicle: &str) -> BlkBlock {
        let mut payload = empty_block("");
        set_param(
            &mut payload,
            "sessionId",
            BlkValue::String(session_id.into()),
        );
        set_param(&mut payload, "outcome", BlkValue::String("win".into()));
        set_param(&mut payload, "localTeam", BlkValue::Int(1));
        set_param(&mut payload, "sessionStart", BlkValue::Real(0.0));
        set_param(&mut payload, "sessionEnd", BlkValue::Real(120.0));
        set_param(&mut payload, "localPlayerId", BlkValue::Int(1));
        let mut lives = empty_block("lives");
        let mut life = empty_block("life");
        set_param(&mut life, "unit", BlkValue::String(vehicle.into()));
        set_param(&mut life, "start", BlkValue::Real(0.0));
        set_param(&mut life, "end", BlkValue::Real(120.0));
        set_param(&mut life, "died", BlkValue::Bool(false));
        lives.blocks.push(life);
        payload.blocks.push(lives);
        let mut events = empty_block("events");
        let mut event = empty_block("e");
        set_param(&mut event, "time", BlkValue::Real(60.0));
        set_param(&mut event, "unit", BlkValue::String(vehicle.into()));
        set_param(&mut event, "code", BlkValue::Int(5));
        set_param(
            &mut event,
            "expClass",
            BlkValue::String("exp_fighter".into()),
        );
        set_param(&mut event, "victim", BlkValue::String("enemy".into()));
        set_param(&mut event, "victimIsPlayer", BlkValue::Bool(true));
        set_param(&mut event, "friendly", BlkValue::Bool(false));
        set_param(
            &mut event,
            "modifier",
            BlkValue::String(String::new().into()),
        );
        set_param(&mut event, "damage", BlkValue::Int(0));
        events.blocks.push(event);
        payload.blocks.push(events);
        payload.blocks.push(empty_block("feed"));
        let mut players = empty_block("players");
        let mut player = empty_block("p");
        set_param(&mut player, "id", BlkValue::Int(1));
        set_param(&mut player, "team", BlkValue::Int(1));
        set_param(&mut player, "kills", BlkValue::Int(1));
        players.blocks.push(player);
        payload.blocks.push(players);
        payload.blocks.push(empty_block("strikes"));
        payload.blocks.push(empty_block("spares"));
        payload
    }

    #[test]
    fn real_pack_battle_settles_into_the_profile_and_log() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let game = Arc::new(crate::game::GameFiles::new(Some(folder.into())));
        let data = Arc::new(crate::game_data::GameDataCache::new(game.clone()));
        let battle_data = data.battle_data().unwrap();
        let modes = data.game_modes().unwrap();
        let profiles = crate::profiles::PlayerProfiles::open(temp.path(), game, data.clone());
        let user_id = "1";
        let initial = profiles.profile_of(user_id).unwrap();
        let game_data = data.get().unwrap();
        let vehicle = crate::profile::owned_vehicles(&initial)
            .into_iter()
            .find(|name| {
                battle_data.economy.vehicle(name).is_some()
                    && game_data.tech_tree.vehicle(name).is_some()
            })
            .unwrap_or_else(|| "p-26a_34_m2".to_string());
        let mode = modes.by_name("air_arcade").expect("air arcade offered");
        let battle = crate::battle::BattleState::new();
        let input = EnqueueBattleInput {
            user_id,
            mode,
            modes: vec![mode],
            country: "country_usa".to_string(),
            slot_vehicles: vec![vehicle.clone()],
            selected_slot: None,
            banned_missions: HashSet::new(),
            disliked_missions: HashSet::new(),
        };
        let launch = BattleMatchmaker::new(&modes, &battle_data, &battle.sessions)
            .enqueue(&input)
            .expect("enqueue");
        let session = battle
            .sessions
            .find_for_user(&launch.session_id, user_id)
            .expect("session");
        let notify = crate::battle::launch_notify::battle_launch_notify(
            &launch,
            battle_data.economy.banner_params_json(
                std::slice::from_ref(&vehicle),
                crate::battle::economy::economy_difficulty(
                    crate::game_modes::ModeDifficulty::Arcade,
                ),
            ),
            &battle_data.economy.mission_scores(),
        )
        .expect("launch notify");
        assert_eq!(notify["from"], "wto_battle");
        assert_eq!(notify["func"], "launch");
        assert_eq!(notify["battle"]["sessionId"], session.session_id.as_str());
        assert!(notify["mission"]["p"].is_array());
        assert!(notify["mission"]["b"].is_array());
        assert_eq!(notify["lobby"]["game_mode_id"], 1);
        let parsed = parse_battle_report(&report_payload(&session.session_id, &vehicle)).unwrap();
        let report = without_support_planes_report(&parsed, &battle_data.support_planes);
        let rules = game_data.rules();
        let efficiency =
            ResearchEfficiency::new(&game_data.research_efficiency, &game_data.tech_tree);
        let deps = BattleSettlementDeps {
            research: &rules,
            efficiency: &efficiency,
            equipment: &game_data.equipment,
            crew: &game_data.crew_skills,
            economy: &battle_data.economy,
            streaks: &battle_data.streaks,
            items: &game_data.items,
            repair: &game_data.repair,
        };
        let mut profile = initial.clone();
        settle_battle(&mut profile, &report, &session, &deps);
        assert_ne!(
            crate::profile::silver_lions(&profile),
            crate::profile::silver_lions(&initial)
        );
        let logs = wt_blk::find_block(&profile, "userlogs").expect("userlogs");
        assert!(logs
            .blocks
            .iter()
            .any(|log| { crate::profile::int_field(log, "type") == Some(EULT_SESSION_RESULT) }));
        // Settling twice directly (as the idempotent action guard prevents) is not expected to
        // panic, but the action itself checks session.settled before calling settle_battle.
        battle.sessions.mark_settled(&session.session_id);
        assert!(
            battle
                .sessions
                .find_for_user(&session.session_id, user_id)
                .unwrap()
                .settled
        );
    }
}
