//! Invests a battle's Research Points: modifications, vehicle branches (with cross-branch
//! redirection) and Expert-to-Ace crew progress.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-rp-investment.ts`
//! (AGPL-3.0-or-later).

use std::collections::HashSet;

use wt_blk::BlkBlock;

use crate::battle::result_log::EarnedRpItem;
use crate::battle::round_js;
use crate::crew::CrewSkillCatalogue;
use crate::datasets::{EconomyDifficulty, ModificationFacts};
use crate::game_modes::UnitClass;
use crate::modifications::{
    is_researchable, pick_default_researchable_module, vehicle_module_state, EquipmentCatalogue,
    ModuleStatus, ProfileEquipmentIndex,
};
use crate::profile::{crew_of, owned_vehicles};
use crate::profile_rules::{
    add_expert_to_ace_rp, branch_excess_rp, clear_expert_to_ace_rp, crew_id_for_vehicle_in_country,
    crew_mut, destination_rp_domain, expert_to_ace_rp, finished_module_research, finished_research,
    module_research_points, module_research_target, owns_modification, research_bonus_battles_used,
    research_points_of, research_target, set_branch_excess_rp, set_finished_module_research,
    set_finished_research, set_module_research_points, set_module_research_target,
    set_research_target, set_specialization, set_vehicle_excess_rp, specialization_of,
    use_research_bonus_battle, vehicle_excess_rp,
};
use crate::research::{
    add_research_points, current_status, refresh_research_state, ResearchEfficiency, ResearchRules,
    TreeVehicle, VehicleKind, VehicleStatus,
};

const EXPERT: i32 = 1;
const ACE: i32 = 2;

/// A vehicle's Research Points of the battle, split as the debriefing shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehicleRp {
    pub vehicle: String,
    pub no_bonus_exp: i64,
    pub prem_acc_exp: i64,
    pub prem_mod_exp: i64,
    pub booster_exp: i64,
    pub skill_bonus_exp: i64,
    /// The sum of the five.
    pub total: i64,
}

pub struct RpContext {
    pub country: String,
    pub required_class: UnitClass,
    pub difficulty: EconomyDifficulty,
    pub now_unix_sec: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResearchPointsUnit {
    pub unit: String,
    pub no_bonus_exp_total: i64,
    pub prem_acc_exp_total: i64,
    pub prem_mod_exp_total: i64,
    pub booster_exp_total: i64,
    pub exp_skill_bonus: i64,
    pub inv_module_name: Option<String>,
    pub inv_module_exp: i64,
    pub module_total: i64,
    pub new_nation_bonus_percent: f64,
    pub new_nation_bonus_exp: i64,
    pub child_bonus_percent: f64,
    pub child_bonus_exp: i64,
    pub rank_diff_penalty_percent: f64,
    pub rank_diff_penalty_exp: i64,
    pub inv_unit_name: Option<String>,
    pub inv_unit_exp: i64,
    pub unit_total: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BranchInvestment {
    /// Unit type suffix of the research branch: Aircraft, Tank, Ship, Boat or Helicopter.
    pub branch_type: String,
    pub unit: String,
    pub invested: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BattleRpResult {
    pub units: Vec<ResearchPointsUnit>,
    pub branches: Vec<BranchInvestment>,
    pub rp_items: Vec<EarnedRpItem>,
}

struct BranchPool {
    country: String,
    branch_type: String,
    target: Option<TreeVehicle>,
    members: Vec<usize>,
    bonus_battle: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn invest_battle_rp(
    profile: &mut BlkBlock,
    earned: &[VehicleRp],
    ctx: &RpContext,
    research: &ResearchRules<'_>,
    efficiency: &ResearchEfficiency<'_>,
    equipment: &EquipmentCatalogue,
    crew_catalogue: &CrewSkillCatalogue,
) -> BattleRpResult {
    refresh_research_state(profile, research);
    let owned: HashSet<String> = owned_vehicles(profile).into_iter().collect();
    let mut units: Vec<ResearchPointsUnit> = Vec::new();
    let mut rp_items: Vec<EarnedRpItem> = Vec::new();
    let mut pools: Vec<BranchPool> = Vec::new();

    for rp in earned {
        if rp.total <= 0 {
            continue;
        }
        let is_owned = owned.contains(&rp.vehicle);
        let module = if is_owned {
            invest_modification_rp(profile, equipment, &rp.vehicle, rp.total)
        } else {
            None
        };
        if let Some(item) = &module {
            rp_items.push(item.clone());
        }
        if is_owned {
            invest_ace_crew_rp(profile, crew_catalogue, &ctx.country, &rp.vehicle, rp.total);
        }
        let Some((country, branch_type)) = branch_of(profile, research, &rp.vehicle, ctx) else {
            continue;
        };
        let pool_index = if let Some(index) = pools
            .iter()
            .position(|pool| pool.country == country && pool.branch_type == branch_type)
        {
            index
        } else {
            let target = research_target_of(profile, research, &country, &branch_type);
            pools.push(BranchPool {
                country: country.clone(),
                branch_type: branch_type.clone(),
                target,
                members: Vec::new(),
                bonus_battle: false,
            });
            pools.len() - 1
        };
        let mut unit = vehicle_research_share(
            rp,
            &mut pools[pool_index],
            profile,
            &owned,
            ctx,
            research,
            efficiency,
        );
        if let Some(item) = &module {
            if let Some(modification) = item.modification.clone().filter(|name| !name.is_empty()) {
                unit.inv_module_name = Some(modification);
            }
        }
        unit.inv_module_exp = module.as_ref().map(|item| item.rp).unwrap_or(0);
        unit.module_total = if is_owned { rp.total } else { 0 };
        let index = units.len();
        units.push(unit);
        pools[pool_index].members.push(index);
    }

    let mut branches = Vec::new();
    for pool in &pools {
        if pool.bonus_battle {
            use_research_bonus_battle(profile, &pool.country, &pool.branch_type, ctx.now_unix_sec);
        }
        if let Some((item, branch)) = invest_branch_pool(profile, research, pool, &mut units) {
            rp_items.push(item);
            branches.push(branch);
        }
    }
    BattleRpResult {
        units,
        branches,
        rp_items,
    }
}

#[allow(clippy::too_many_arguments)]
fn vehicle_research_share(
    rp: &VehicleRp,
    pool: &mut BranchPool,
    profile: &mut BlkBlock,
    owned: &HashSet<String>,
    ctx: &RpContext,
    research: &ResearchRules<'_>,
    efficiency: &ResearchEfficiency<'_>,
) -> ResearchPointsUnit {
    let mut unit = ResearchPointsUnit {
        unit: rp.vehicle.clone(),
        no_bonus_exp_total: rp.no_bonus_exp,
        prem_acc_exp_total: rp.prem_acc_exp,
        prem_mod_exp_total: rp.prem_mod_exp,
        booster_exp_total: rp.booster_exp,
        exp_skill_bonus: rp.skill_bonus_exp,
        inv_module_name: None,
        inv_module_exp: 0,
        module_total: 0,
        new_nation_bonus_percent: 0.0,
        new_nation_bonus_exp: 0,
        child_bonus_percent: 0.0,
        child_bonus_exp: 0,
        rank_diff_penalty_percent: 0.0,
        rank_diff_penalty_exp: 0,
        inv_unit_name: None,
        inv_unit_exp: 0,
        unit_total: rp.total,
    };
    let played = research.tech_tree.vehicle(&rp.vehicle);
    let Some(target) = pool.target.clone() else {
        return unit;
    };
    let Some(played) = played else {
        return unit;
    };
    let mut nation_percent = efficiency.nation_bonus_percent(&target, owned);
    if nation_percent > 0.0
        && !pool.bonus_battle
        && research_bonus_battles_used(profile, &pool.country, &pool.branch_type, ctx.now_unix_sec)
            >= efficiency.daily_bonus_battles()
    {
        nation_percent = 0.0;
    }
    if nation_percent > 0.0 && rp.no_bonus_exp > 0 {
        pool.bonus_battle = true;
    }
    let nation_exp = round_js(rp.no_bonus_exp as f64 * nation_percent / 100.0);
    let terms = efficiency.terms_for(played, &target, ctx.difficulty);
    let boosted = rp.total + nation_exp;
    let child_bonus_exp = round_js(boosted as f64 * terms.child_bonus_percent / 100.0);
    let rank_diff_penalty_exp = round_js(boosted as f64 * terms.rank_diff_penalty_percent / 100.0);
    unit.new_nation_bonus_percent = if nation_exp > 0 { nation_percent } else { 0.0 };
    unit.new_nation_bonus_exp = nation_exp;
    unit.child_bonus_percent = terms.child_bonus_percent;
    unit.child_bonus_exp = child_bonus_exp;
    unit.rank_diff_penalty_percent = terms.rank_diff_penalty_percent;
    unit.rank_diff_penalty_exp = rank_diff_penalty_exp;
    unit.inv_unit_name = Some(target.name.clone());
    unit.unit_total = (boosted + child_bonus_exp - rank_diff_penalty_exp).max(0);
    unit
}

fn branch_of(
    profile: &BlkBlock,
    research: &ResearchRules<'_>,
    vehicle: &str,
    ctx: &RpContext,
) -> Option<(String, String)> {
    if let Some(played) = research.tech_tree.vehicle(vehicle) {
        let country = played.country.clone();
        let branch_type = redirected_branch(profile, research, &country, played.vehicle_type);
        return Some((country, branch_type));
    }
    let fallback = fallback_branch(profile, research, &ctx.country, ctx.required_class);
    let branch_type = redirected_branch(profile, research, &ctx.country, fallback.as_str());
    Some((ctx.country.clone(), branch_type))
}

fn redirected_branch(
    profile: &BlkBlock,
    research: &ResearchRules<'_>,
    country: &str,
    branch_type: &str,
) -> String {
    let Some(destination) = destination_rp_domain(profile, country, branch_type) else {
        return branch_type.to_string();
    };
    if has_unresearched_branch_vehicle(profile, research, country, &destination) {
        destination
    } else {
        branch_type.to_string()
    }
}

fn fallback_branch(
    profile: &BlkBlock,
    _research: &ResearchRules<'_>,
    country: &str,
    required_class: UnitClass,
) -> String {
    let preferred: &[&str] = match required_class {
        UnitClass::Tank => &["Tank", "Aircraft", "Helicopter", "Boat", "Ship"],
        UnitClass::Aircraft => &["Aircraft", "Helicopter", "Tank", "Boat", "Ship"],
        UnitClass::Helicopter => &["Helicopter", "Aircraft", "Tank", "Boat", "Ship"],
        UnitClass::Ship => &["Ship", "Boat", "Aircraft", "Tank", "Helicopter"],
    };
    preferred
        .iter()
        .find(|branch| !research_target(profile, country, branch).is_empty())
        .copied()
        .unwrap_or(preferred[0])
        .to_string()
}

fn research_target_of(
    profile: &BlkBlock,
    research: &ResearchRules<'_>,
    country: &str,
    branch_type: &str,
) -> Option<TreeVehicle> {
    let name = research_target(profile, country, branch_type);
    if name.is_empty() {
        return None;
    }
    let target = research.tech_tree.vehicle(&name)?;
    if target.research_points <= 0 {
        return None;
    }
    if current_status(profile, research, &target.name) == Some(VehicleStatus::CAN_RESEARCH) {
        Some(target.clone())
    } else {
        None
    }
}

fn invest_branch_pool(
    profile: &mut BlkBlock,
    research: &ResearchRules<'_>,
    pool: &BranchPool,
    units: &mut [ResearchPointsUnit],
) -> Option<(EarnedRpItem, BranchInvestment)> {
    let amount: i64 = pool
        .members
        .iter()
        .map(|index| units[*index].unit_total)
        .sum();
    if amount <= 0 {
        return None;
    }
    let country = &pool.country;
    let branch_type = &pool.branch_type;
    let Some(target) = &pool.target else {
        if !has_unresearched_branch_vehicle(profile, research, country, branch_type) {
            return None;
        }
        set_branch_excess_rp(
            profile,
            country,
            branch_type,
            branch_excess_rp(profile, country, branch_type) + amount,
        );
        let label_unit = finished_research(profile, country, branch_type);
        if label_unit.is_empty() {
            return None;
        }
        return Some((
            EarnedRpItem {
                unit: label_unit.clone(),
                modification: None,
                rp: 0,
                excess_rp: amount,
            },
            BranchInvestment {
                branch_type: branch_type.clone(),
                unit: label_unit,
                invested: 0,
                total: amount,
            },
        ));
    };
    let before = research_points_of(profile, &target.name);
    let invested = amount.min((target.research_points - before).max(0));
    let remaining = amount - invested;
    if invested > 0 {
        add_research_points(profile, target, invested);
    }
    let mut left = invested;
    for index in &pool.members {
        let member = &mut units[*index];
        member.inv_unit_exp = left.min(member.unit_total);
        left -= member.inv_unit_exp;
    }
    let mut banked_excess = 0;
    if before + invested >= target.research_points {
        set_research_target(profile, country, branch_type, "");
        set_finished_research(profile, country, branch_type, &target.name);
        if has_unresearched_branch_vehicle(profile, research, country, branch_type) {
            if remaining > 0 {
                set_branch_excess_rp(
                    profile,
                    country,
                    branch_type,
                    branch_excess_rp(profile, country, branch_type) + remaining,
                );
                banked_excess = remaining;
            }
        } else {
            set_branch_excess_rp(profile, country, branch_type, 0);
        }
    }
    Some((
        EarnedRpItem {
            unit: target.name.clone(),
            modification: None,
            rp: invested,
            excess_rp: banked_excess,
        },
        BranchInvestment {
            branch_type: branch_type.clone(),
            unit: target.name.clone(),
            invested,
            total: amount,
        },
    ))
}

fn invest_modification_rp(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle_name: &str,
    amount: i64,
) -> Option<EarnedRpItem> {
    let equipment = catalogue.vehicle(vehicle_name)?;
    if amount <= 0 {
        return None;
    }
    let state = {
        let index = ProfileEquipmentIndex::new(profile);
        vehicle_module_state(&index, equipment)
    };
    let mut target_name = module_research_target(profile, vehicle_name);
    if !target_name.is_empty()
        && state.statuses.get(&target_name).copied() != Some(ModuleStatus::CAN_RESEARCH)
    {
        target_name.clear();
        set_module_research_target(profile, vehicle_name, "");
    }
    if target_name.is_empty()
        && finished_module_research(profile, vehicle_name).is_empty()
        && vehicle_excess_rp(profile, vehicle_name) == 0
    {
        target_name = pick_default_researchable_module(equipment, &state);
        if !target_name.is_empty() {
            set_module_research_target(profile, vehicle_name, &target_name);
        }
    }
    if target_name.is_empty() {
        if !has_unresearched_modification(profile, vehicle_name, &equipment.modifications) {
            return None;
        }
        set_vehicle_excess_rp(
            profile,
            vehicle_name,
            vehicle_excess_rp(profile, vehicle_name) + amount,
        );
        return Some(EarnedRpItem {
            unit: vehicle_name.to_string(),
            modification: None,
            rp: 0,
            excess_rp: amount,
        });
    }
    let modification = catalogue.modification(vehicle_name, &target_name)?;
    if modification.research_points <= 0 {
        return None;
    }
    let before = module_research_points(profile, vehicle_name, &target_name);
    let invested = amount.min((modification.research_points - before).max(0));
    let leftover = amount - invested;
    if invested > 0 {
        set_module_research_points(profile, vehicle_name, &target_name, before + invested);
    }
    let mut banked_excess = 0;
    if before + invested >= modification.research_points {
        set_module_research_target(profile, vehicle_name, "");
        set_finished_module_research(profile, vehicle_name, &target_name);
        if has_unresearched_modification(profile, vehicle_name, &equipment.modifications) {
            if leftover > 0 {
                set_vehicle_excess_rp(
                    profile,
                    vehicle_name,
                    vehicle_excess_rp(profile, vehicle_name) + leftover,
                );
                banked_excess = leftover;
            }
        } else {
            set_vehicle_excess_rp(profile, vehicle_name, 0);
        }
    }
    Some(EarnedRpItem {
        unit: vehicle_name.to_string(),
        modification: Some(target_name),
        rp: invested,
        excess_rp: banked_excess,
    })
}

fn has_unresearched_modification(
    profile: &BlkBlock,
    vehicle: &str,
    modifications: &[ModificationFacts],
) -> bool {
    modifications.iter().any(|modification| {
        is_researchable(modification)
            && !(owns_modification(profile, vehicle, &modification.name)
                || module_research_points(profile, vehicle, &modification.name)
                    >= modification.research_points)
    })
}

fn has_unresearched_branch_vehicle(
    profile: &BlkBlock,
    research: &ResearchRules<'_>,
    country: &str,
    branch_type: &str,
) -> bool {
    let owned: HashSet<String> = owned_vehicles(profile).into_iter().collect();
    for vehicle in research.tech_tree.all() {
        if vehicle.kind != VehicleKind::Research
            || vehicle.country != country
            || vehicle.vehicle_type != branch_type
        {
            continue;
        }
        if !owned.contains(&vehicle.name)
            && research_points_of(profile, &vehicle.name) < vehicle.research_points
        {
            return true;
        }
    }
    false
}

fn invest_ace_crew_rp(
    profile: &mut BlkBlock,
    catalogue: &CrewSkillCatalogue,
    country: &str,
    vehicle_name: &str,
    amount: i64,
) {
    let Some(target_rp) = catalogue
        .training(vehicle_name)
        .map(|training| training.ace_research_points)
        .filter(|target| *target > 0)
    else {
        return;
    };
    let Some(crew_id) = crew_id_for_vehicle_in_country(profile, country, vehicle_name) else {
        return;
    };
    let is_expert = crew_of(profile, crew_id)
        .is_some_and(|crew| specialization_of(crew, vehicle_name) == EXPERT);
    if !is_expert {
        return;
    }
    let Some(crew) = crew_mut(profile, crew_id) else {
        return;
    };
    add_expert_to_ace_rp(crew, vehicle_name, amount, target_rp);
    if expert_to_ace_rp(crew, vehicle_name) >= target_rp {
        set_specialization(crew, vehicle_name, ACE);
        clear_expert_to_ace_rp(crew, vehicle_name);
    }
}
