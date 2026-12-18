//! Research and purchase rules: the tech tree, vehicle and unlock statuses, opening ranks,
//! choosing and finishing research, buying vehicles and crew slots.
//!
//! Ported from WT-Offline `apps/server/src/research` and `apps/server/src/items/personal-discounts.ts`
//! (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use wt_blk::{ensure_block, find_block, find_block_mut, BlkBlock, BlkValue};

use crate::datasets::{
    CatalogueVehicle, CrewSlotPrice, EraRequirements, UnlockDefinition, UnlockMode,
    VEHICLE_UNLOCK_TYPE,
};
use crate::profile::{
    add_crew, add_owned_vehicle, add_unlock, crew_count_of, earned_unlocks, int_field,
    open_rank as profile_open_rank, open_ranks_up_to, owned_vehicles, set_int,
};
use crate::profile_rules::{
    active_uids, balance_of, branch_excess_rp, can_afford, finished_research, free_research_points,
    item_record, item_record_mut, pay, remove_item, research_points_of, research_target,
    set_branch_excess_rp, set_finished_research, set_research_points, set_research_target,
    spend_free_research_points, Price,
};

// ---------------------------------------------------------------------------------------
// Rule outcomes
// ---------------------------------------------------------------------------------------

/// Why a research or purchase rule refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Unknown vehicle, wrong type, malformed request.
    BadParams,
    /// The vehicle's status does not allow it.
    NotAvailable,
    /// The price the client offered is not the current price.
    PriceChanged,
    NotEnoughMoney,
    NotEnoughResearchPoints,
    NotEnoughSkillPoints,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::BadParams => "BAD_PARAMS",
            Refusal::NotAvailable => "NOT_AVAILABLE",
            Refusal::PriceChanged => "PRICE_CHANGED",
            Refusal::NotEnoughMoney => "NOT_ENOUGH_MONEY",
            Refusal::NotEnoughResearchPoints => "NOT_ENOUGH_RESEARCH_POINTS",
            Refusal::NotEnoughSkillPoints => "NOT_ENOUGH_SKILL_POINTS",
        }
    }
}

pub type RuleOutcome = std::result::Result<(), Refusal>;

// ---------------------------------------------------------------------------------------
// Vehicle types
// ---------------------------------------------------------------------------------------

/// Vehicle types as the client numbers and names them.
pub const VEHICLE_TYPES: [&str; 7] = [
    "Aircraft",
    "Tank",
    "Ship",
    "Helicopter",
    "Boat",
    "Human",
    "Transport",
];

pub fn vehicle_type_of_class(unit_class: &str) -> Option<&'static str> {
    Some(match unit_class {
        "exp_fighter" | "exp_bomber" | "exp_assault" => "Aircraft",
        "exp_tank" | "exp_heavy_tank" | "exp_tank_destroyer" | "exp_SPAA" => "Tank",
        "exp_ship" | "exp_destroyer" | "exp_cruiser" => "Ship",
        "exp_torpedo_boat"
        | "exp_gun_boat"
        | "exp_torpedo_gun_boat"
        | "exp_submarine_chaser"
        | "exp_naval_ferry_barge" => "Boat",
        "exp_helicopter" => "Helicopter",
        "exp_human" => "Human",
        "exp_transport" => "Transport",
        _ => return None,
    })
}

pub fn vehicle_type_of_branch(branch: &str) -> Option<&'static str> {
    Some(match branch {
        "aviation" => "Aircraft",
        "army" => "Tank",
        "ships" => "Ship",
        "helicopters" => "Helicopter",
        "boats" => "Boat",
        _ => return None,
    })
}

pub fn vehicle_type_by_id(id: i64) -> Option<&'static str> {
    usize::try_from(id)
        .ok()
        .and_then(|index| VEHICLE_TYPES.get(index).copied())
}

// ---------------------------------------------------------------------------------------
// The tech tree
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleKind {
    Part,
    Hidden,
    Squadron,
    Gift,
    Event,
    Premium,
    Research,
    Purchase,
}

impl VehicleKind {
    pub fn is_premium_like(self) -> bool {
        matches!(
            self,
            VehicleKind::Premium | VehicleKind::Gift | VehicleKind::Event
        )
    }
}

#[derive(Debug, Clone)]
pub struct TreeVehicle {
    pub name: String,
    pub country: String,
    pub unit_class: String,
    pub rank: i32,
    pub requires: Option<String>,
    pub research_points: i64,
    pub silver_lions: i64,
    pub golden_eagles: i64,
    pub premium_pack: bool,
    pub gift: bool,
    pub event: bool,
    pub research_type: Option<String>,
    pub in_tech_tree: bool,
    pub tree_order: i32,
    pub required_unlock: Option<String>,
    pub parts: Vec<String>,
    pub only_shown_when_owned: bool,
    pub economic_rank: i32,
    pub economic_rank_arcade: i32,
    pub economic_rank_historical: i32,
    pub economic_rank_simulation: i32,
    pub economic_rank_tank_historical: Option<i32>,
    pub economic_rank_tank_simulation: Option<i32>,
    pub vehicle_type: &'static str,
    pub kind: VehicleKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub country: String,
    pub vehicle_type: &'static str,
    pub highest_rank: i32,
}

pub struct TechTree {
    vehicles: HashMap<String, TreeVehicle>,
    /// In insertion order (catalogue order).
    order: Vec<String>,
}

impl TechTree {
    pub fn new(catalogue: &[CatalogueVehicle]) -> Self {
        let parts: HashSet<String> = catalogue
            .iter()
            .filter(|vehicle| vehicle.in_tech_tree)
            .flat_map(|vehicle| vehicle.parts.iter().cloned())
            .collect();
        let mut vehicles = HashMap::new();
        let mut order = Vec::new();
        for vehicle in catalogue {
            let (Some(vehicle_type), false) = (
                vehicle_type_of_class(&vehicle.unit_class),
                vehicle.country.is_empty(),
            ) else {
                continue;
            };
            let kind = kind_of(vehicle, &parts);
            order.push(vehicle.name.clone());
            vehicles.insert(
                vehicle.name.clone(),
                TreeVehicle {
                    name: vehicle.name.clone(),
                    country: vehicle.country.clone(),
                    unit_class: vehicle.unit_class.clone(),
                    rank: vehicle.rank,
                    requires: vehicle.requires.clone(),
                    research_points: vehicle.research_points,
                    silver_lions: vehicle.silver_lions,
                    golden_eagles: vehicle.golden_eagles,
                    premium_pack: vehicle.premium_pack,
                    gift: vehicle.gift,
                    event: vehicle.event,
                    research_type: vehicle.research_type.clone(),
                    in_tech_tree: vehicle.in_tech_tree,
                    tree_order: vehicle.tree_order,
                    required_unlock: vehicle.required_unlock.clone(),
                    parts: vehicle.parts.clone(),
                    only_shown_when_owned: vehicle.only_shown_when_owned,
                    economic_rank: vehicle.economic_rank,
                    economic_rank_arcade: vehicle.economic_rank_arcade,
                    economic_rank_historical: vehicle.economic_rank_historical,
                    economic_rank_simulation: vehicle.economic_rank_simulation,
                    economic_rank_tank_historical: vehicle.economic_rank_tank_historical,
                    economic_rank_tank_simulation: vehicle.economic_rank_tank_simulation,
                    vehicle_type,
                    kind,
                },
            );
        }
        Self { vehicles, order }
    }

    pub fn vehicle(&self, name: &str) -> Option<&TreeVehicle> {
        self.vehicles.get(name)
    }

    pub fn all(&self) -> impl Iterator<Item = &TreeVehicle> {
        self.order.iter().filter_map(|name| self.vehicles.get(name))
    }

    /// The countries and vehicle types that have vehicles in the tech tree, with their
    /// highest rank.
    pub fn branches(&self) -> Vec<Branch> {
        let mut highest: HashMap<String, Branch> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for vehicle in self.all() {
            if !vehicle.in_tech_tree {
                continue;
            }
            let key = format!("{}/{}", vehicle.country, vehicle.vehicle_type);
            match highest.get_mut(&key) {
                Some(branch) => branch.highest_rank = branch.highest_rank.max(vehicle.rank),
                None => {
                    order.push(key.clone());
                    highest.insert(
                        key,
                        Branch {
                            country: vehicle.country.clone(),
                            vehicle_type: vehicle.vehicle_type,
                            highest_rank: vehicle.rank,
                        },
                    );
                }
            }
        }
        order
            .into_iter()
            .filter_map(|key| highest.remove(&key))
            .collect()
    }

    pub fn has_country(&self, country: &str) -> bool {
        self.all()
            .any(|vehicle| vehicle.in_tech_tree && vehicle.country == country)
    }
}

fn kind_of(vehicle: &CatalogueVehicle, parts: &HashSet<String>) -> VehicleKind {
    if parts.contains(&vehicle.name) {
        VehicleKind::Part
    } else if vehicle.only_shown_when_owned {
        VehicleKind::Hidden
    } else if vehicle.research_type.as_deref() == Some("clanVehicle") {
        VehicleKind::Squadron
    } else if vehicle.gift {
        VehicleKind::Gift
    } else if vehicle.event {
        VehicleKind::Event
    } else if vehicle.golden_eagles > 0 || vehicle.premium_pack {
        VehicleKind::Premium
    } else if vehicle.research_points > 0 {
        VehicleKind::Research
    } else {
        VehicleKind::Purchase
    }
}

// ---------------------------------------------------------------------------------------
// Research rules bundle
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoTargetPick {
    LowestRank,
    HighestRank,
    TreeOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResearchTuning {
    pub prefer_line_successor: bool,
    pub auto_target_pick: AutoTargetPick,
}

impl Default for ResearchTuning {
    fn default() -> Self {
        Self {
            prefer_line_successor: true,
            auto_target_pick: AutoTargetPick::HighestRank,
        }
    }
}

pub struct ResearchRules<'a> {
    pub tech_tree: &'a TechTree,
    pub era_requirements: &'a EraRequirements,
    pub vehicle_unlocks: &'a [UnlockDefinition],
    pub crew_slot_prices: &'a [Option<CrewSlotPrice>],
    pub research_points_per_golden_eagle: i64,
    pub tuning: ResearchTuning,
}

// ---------------------------------------------------------------------------------------
// Vehicle statuses
// ---------------------------------------------------------------------------------------

pub struct VehicleStatus;

impl VehicleStatus {
    pub const LOCKED: i32 = 1;
    pub const CAN_RESEARCH: i32 = 2;
    pub const CAN_BUY: i32 = 8;
    pub const RESEARCHED: i32 = 0x40;
}

/// Status of every vehicle the player does not own.
pub fn vehicle_statuses(
    profile: &BlkBlock,
    owned: &HashSet<String>,
    earned_unlocks: &HashSet<String>,
    tech_tree: &TechTree,
) -> HashMap<String, i32> {
    let mut eras: HashMap<String, i64> = HashMap::new();
    if let Some(eras_block) = find_block(profile, "eras") {
        for param in &eras_block.params {
            if let BlkValue::Int(value) = &param.value {
                eras.insert(param.name.to_string_lossy().into_owned(), i64::from(*value));
            }
        }
    }
    let mut rp_by_vehicle: HashMap<String, i64> = HashMap::new();
    if let Some(research_block) = find_block(profile, "unitResearch") {
        for entry in &research_block.blocks {
            if let Some(value) = int_field(entry, "exp") {
                rp_by_vehicle.insert(entry.name.to_string_lossy().into_owned(), value);
            }
        }
    }
    let mut statuses: HashMap<String, i32> = HashMap::new();
    for vehicle in tech_tree.all() {
        if !owned.contains(&vehicle.name) {
            status_of(
                vehicle,
                owned,
                earned_unlocks,
                tech_tree,
                &eras,
                &rp_by_vehicle,
                &mut statuses,
            );
        }
    }
    statuses
}

#[derive(Clone, Copy)]
enum NameStatus {
    Owned,
    Status(i32),
    Unknown,
}

fn status_of_name(
    name: &str,
    owned: &HashSet<String>,
    earned_unlocks: &HashSet<String>,
    tech_tree: &TechTree,
    eras: &HashMap<String, i64>,
    rp_by_vehicle: &HashMap<String, i64>,
    statuses: &mut HashMap<String, i32>,
) -> NameStatus {
    if owned.contains(name) {
        return NameStatus::Owned;
    }
    match tech_tree.vehicle(name) {
        Some(vehicle) => NameStatus::Status(status_of(
            vehicle,
            owned,
            earned_unlocks,
            tech_tree,
            eras,
            rp_by_vehicle,
            statuses,
        )),
        None => NameStatus::Unknown,
    }
}

fn status_of(
    vehicle: &TreeVehicle,
    owned: &HashSet<String>,
    earned_unlocks: &HashSet<String>,
    tech_tree: &TechTree,
    eras: &HashMap<String, i64>,
    rp_by_vehicle: &HashMap<String, i64>,
    statuses: &mut HashMap<String, i32>,
) -> i32 {
    if let Some(status) = statuses.get(&vehicle.name) {
        return *status;
    }
    // Locked while being worked out, so a loop in the previous-vehicle data cannot recurse forever.
    statuses.insert(vehicle.name.clone(), VehicleStatus::LOCKED);
    let status = compute_status(
        vehicle,
        owned,
        earned_unlocks,
        tech_tree,
        eras,
        rp_by_vehicle,
        statuses,
    );
    statuses.insert(vehicle.name.clone(), status);
    status
}

fn compute_status(
    vehicle: &TreeVehicle,
    owned: &HashSet<String>,
    earned_unlocks: &HashSet<String>,
    tech_tree: &TechTree,
    eras: &HashMap<String, i64>,
    rp_by_vehicle: &HashMap<String, i64>,
    statuses: &mut HashMap<String, i32>,
) -> i32 {
    let unavailable = matches!(
        vehicle.kind,
        VehicleKind::Part | VehicleKind::Hidden | VehicleKind::Gift | VehicleKind::Event
    );
    if !vehicle.in_tech_tree || unavailable {
        return VehicleStatus::LOCKED;
    }
    if let Some(required) = &vehicle.required_unlock {
        if !earned_unlocks.contains(required) {
            return VehicleStatus::LOCKED;
        }
    }
    if vehicle.kind == VehicleKind::Premium {
        return VehicleStatus::CAN_BUY;
    }
    if vehicle.kind != VehicleKind::Squadron {
        let key = format!("{}_{}", vehicle.vehicle_type, vehicle.country);
        if eras.get(&key).copied().unwrap_or(0) < i64::from(vehicle.rank) {
            return VehicleStatus::LOCKED;
        }
    }
    let previous = match &vehicle.requires {
        None => NameStatus::Owned,
        Some(previous) => status_of_name(
            previous,
            owned,
            earned_unlocks,
            tech_tree,
            eras,
            rp_by_vehicle,
            statuses,
        ),
    };
    if rp_by_vehicle.get(&vehicle.name).copied().unwrap_or(0) >= vehicle.research_points {
        return if matches!(previous, NameStatus::Owned) {
            VehicleStatus::CAN_BUY
        } else {
            VehicleStatus::RESEARCHED
        };
    }
    let previous_researched = match previous {
        NameStatus::Owned => true,
        NameStatus::Status(status) => {
            status == VehicleStatus::CAN_BUY || status == VehicleStatus::RESEARCHED
        }
        NameStatus::Unknown => false,
    };
    if previous_researched {
        VehicleStatus::CAN_RESEARCH
    } else {
        VehicleStatus::LOCKED
    }
}

pub fn current_status(profile: &BlkBlock, rules: &ResearchRules<'_>, vehicle: &str) -> Option<i32> {
    let owned: HashSet<String> = owned_vehicles(profile).into_iter().collect();
    let earned: HashSet<String> = earned_unlocks(profile).into_iter().collect();
    vehicle_statuses(profile, &owned, &earned, rules.tech_tree)
        .get(vehicle)
        .copied()
}

pub fn is_researched(vehicle: &TreeVehicle, profile: &BlkBlock) -> bool {
    research_points_of(profile, &vehicle.name) >= vehicle.research_points
}

// ---------------------------------------------------------------------------------------
// Opening ranks and earning unlocks
// ---------------------------------------------------------------------------------------

/// Open every rank the owned vehicles allow; ranks never close.
pub fn open_earned_ranks(
    profile: &mut BlkBlock,
    owned: &HashSet<String>,
    tech_tree: &TechTree,
    requirements: &EraRequirements,
) -> bool {
    let mut owned_by_rank: HashMap<String, i64> = HashMap::new();
    for vehicle in tech_tree.all() {
        if owned.contains(&vehicle.name) {
            let key = format!(
                "{}/{}/{}",
                vehicle.country, vehicle.vehicle_type, vehicle.rank
            );
            *owned_by_rank.entry(key).or_insert(0) += 1;
        }
    }
    let mut changed = false;
    for branch in tech_tree.branches() {
        let mut open = 1;
        while open < branch.highest_rank {
            let key = format!("{}/{}/{}", branch.country, branch.vehicle_type, open);
            let owned_count = owned_by_rank.get(&key).copied().unwrap_or(0);
            if owned_count
                < vehicles_needed(requirements, &branch.country, branch.vehicle_type, open)
            {
                break;
            }
            open += 1;
        }
        let before = profile_open_rank(profile, &branch.country, branch.vehicle_type);
        open_ranks_up_to(profile, &branch.country, branch.vehicle_type, open);
        if profile_open_rank(profile, &branch.country, branch.vehicle_type) != before {
            changed = true;
        }
    }
    changed
}

fn vehicles_needed(
    requirements: &EraRequirements,
    country: &str,
    vehicle_type: &str,
    rank: i32,
) -> i64 {
    let Some(for_country) = requirements.get(country) else {
        return 0;
    };
    for_country
        .get(&format!("needBuyToOpenNextInEra{vehicle_type}{rank}"))
        .or_else(|| for_country.get(&format!("needBuyToOpenNextInEra{rank}")))
        .copied()
        .unwrap_or(0)
}

/// Earn every unlock whose condition holds; returns whether anything changed.
pub fn earn_vehicle_unlocks(
    profile: &mut BlkBlock,
    earned: &mut HashSet<String>,
    owned: &mut HashSet<String>,
    definitions: &[UnlockDefinition],
    tech_tree: &TechTree,
) -> bool {
    let mut changed = false;
    for definition in definitions {
        if earned.contains(&definition.id)
            || !definition
                .modes
                .iter()
                .any(|mode| mode_holds(mode, profile, earned, owned, tech_tree))
        {
            continue;
        }
        add_unlock(profile, &definition.id);
        earned.insert(definition.id.clone());
        if definition.unlock_type == VEHICLE_UNLOCK_TYPE
            && tech_tree.vehicle(&definition.id).is_some()
            && !owned.contains(&definition.id)
        {
            add_owned_vehicle(profile, &definition.id);
            owned.insert(definition.id.clone());
        }
        changed = true;
    }
    changed
}

fn mode_holds(
    mode: &UnlockMode,
    profile: &BlkBlock,
    earned: &HashSet<String>,
    owned: &HashSet<String>,
    tech_tree: &TechTree,
) -> bool {
    if mode.has_other_conditions {
        return false;
    }
    match mode.mode_type.as_str() {
        "char_unlocks" => {
            let needed = mode.num.unwrap_or(mode.unlocks.len() as i64);
            mode.unlocks
                .iter()
                .filter(|unlock| earned.contains(*unlock))
                .count() as i64
                >= needed
        }
        "char_aircrafts_in_era" => owned_in_era(mode, owned, tech_tree) >= mode.num.unwrap_or(1),
        "char_player_era" => {
            let (Some(country), Some(era)) = (&mode.country, mode.era) else {
                return false;
            };
            unlock_types(mode).iter().any(|vehicle_type| {
                i64::from(profile_open_rank(profile, country, vehicle_type)) >= era
            })
        }
        _ => false,
    }
}

fn owned_in_era(mode: &UnlockMode, owned: &HashSet<String>, tech_tree: &TechTree) -> i64 {
    let types = unlock_types(mode);
    let era = mode.era.unwrap_or(1) as i32;
    let mut count = 0;
    for name in owned {
        let Some(vehicle) = tech_tree.vehicle(name) else {
            continue;
        };
        if !types.contains(&vehicle.vehicle_type) {
            continue;
        }
        if let Some(country) = &mode.country {
            if &vehicle.country != country {
                continue;
            }
        }
        if mode.rank_exactly.unwrap_or(false) {
            if vehicle.rank != era {
                continue;
            }
        } else if vehicle.rank < era {
            continue;
        }
        if !mode.premium.unwrap_or(false) && vehicle.kind.is_premium_like() {
            continue;
        }
        if !mode.clan_units.unwrap_or(false) && vehicle.kind == VehicleKind::Squadron {
            continue;
        }
        count += 1;
    }
    count
}

fn unlock_types(mode: &UnlockMode) -> Vec<&'static str> {
    let mut types = Vec::new();
    for unit_class in &mode.unit_classes {
        let classes: &[&str] = match unit_class.as_str() {
            "aircraft" => &["Aircraft", "Helicopter"],
            "aircraft_only" => &["Aircraft"],
            "helicopter" => &["Helicopter"],
            "tank" => &["Tank"],
            "ship" => &["Ship"],
            "boat" => &["Boat"],
            _ => &[],
        };
        for class in classes {
            if !types.contains(class) {
                types.push(class);
            }
        }
    }
    types
}

// ---------------------------------------------------------------------------------------
// Bringing the research state up to date
// ---------------------------------------------------------------------------------------

const MAX_ROUNDS: usize = 16;

pub fn refresh_research_state(profile: &mut BlkBlock, rules: &ResearchRules<'_>) {
    let mut owned: HashSet<String> = owned_vehicles(profile).into_iter().collect();
    let mut earned: HashSet<String> = earned_unlocks(profile).into_iter().collect();
    for _ in 0..MAX_ROUNDS {
        let ranks_changed =
            open_earned_ranks(profile, &owned, rules.tech_tree, rules.era_requirements);
        let unlocks_changed = earn_vehicle_unlocks(
            profile,
            &mut earned,
            &mut owned,
            rules.vehicle_unlocks,
            rules.tech_tree,
        );
        if !ranks_changed && !unlocks_changed {
            break;
        }
    }

    let statuses = vehicle_statuses(profile, &owned, &earned, rules.tech_tree);
    let existing: HashMap<String, i64> = find_block(profile, "unitResearch")
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|entry| {
                    (
                        entry.name.to_string_lossy().into_owned(),
                        int_field(entry, "exp").unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut removed: HashSet<String> = HashSet::new();
    for vehicle in rules.tech_tree.all() {
        let status = statuses.get(&vehicle.name).copied();
        let rp = existing.get(&vehicle.name).copied().unwrap_or(0);
        if status.is_none() || (status == Some(VehicleStatus::LOCKED) && rp == 0) {
            if existing.contains_key(&vehicle.name) {
                removed.insert(vehicle.name.clone());
            }
        } else if let Some(status) = status {
            let research_block = ensure_block(profile, "unitResearch");
            let entry = match research_block
                .blocks
                .iter_mut()
                .find(|entry| entry.name == vehicle.name.as_str())
            {
                Some(entry) => entry,
                None => {
                    research_block
                        .blocks
                        .push(BlkBlock::new(vehicle.name.as_str()));
                    research_block.blocks.last_mut().expect("just pushed")
                }
            };
            set_int(entry, "unitStatus", status);
        }
    }
    if !removed.is_empty() {
        if let Some(research_block) = find_block_mut(profile, "unitResearch") {
            research_block
                .blocks
                .retain(|entry| !removed.contains(entry.name.as_str().unwrap_or("")));
        }
    }

    let candidates = research_candidates(rules, &statuses);
    let unresearched_branches = branches_with_unresearched_tree_vehicles(rules, &statuses);
    for branch in rules.tech_tree.branches() {
        let key = format!("{}/{}", branch.country, branch.vehicle_type);
        if !unresearched_branches.contains(&key) {
            set_branch_excess_rp(profile, &branch.country, branch.vehicle_type, 0);
        }
        let target = research_target(profile, &branch.country, branch.vehicle_type);
        if !target.is_empty() && statuses.get(&target).copied() == Some(VehicleStatus::CAN_RESEARCH)
        {
            continue;
        }
        if !target.is_empty() {
            set_research_target(profile, &branch.country, branch.vehicle_type, "");
        }
        let previous = finished_research(profile, &branch.country, branch.vehicle_type);
        let excess = branch_excess_rp(profile, &branch.country, branch.vehicle_type);
        if !previous.is_empty() || excess == 0 {
            let previous_unit = if target.is_empty() {
                previous.as_str()
            } else {
                target.as_str()
            };
            let branch_candidates = candidates.get(&key).map(Vec::as_slice).unwrap_or(&[]);
            let next = pick_research_target(branch_candidates, &rules.tuning, previous_unit);
            set_research_target(
                profile,
                &branch.country,
                branch.vehicle_type,
                next.map(|vehicle| vehicle.name.as_str()).unwrap_or(""),
            );
        }
    }
}

fn research_candidates<'a>(
    rules: &ResearchRules<'a>,
    statuses: &HashMap<String, i32>,
) -> HashMap<String, Vec<&'a TreeVehicle>> {
    let mut by_branch: HashMap<String, Vec<&'a TreeVehicle>> = HashMap::new();
    for vehicle in rules.tech_tree.all() {
        if vehicle.kind != VehicleKind::Research
            || statuses.get(&vehicle.name).copied() != Some(VehicleStatus::CAN_RESEARCH)
        {
            continue;
        }
        let key = format!("{}/{}", vehicle.country, vehicle.vehicle_type);
        by_branch.entry(key).or_default().push(vehicle);
    }
    by_branch
}

fn branches_with_unresearched_tree_vehicles(
    rules: &ResearchRules<'_>,
    statuses: &HashMap<String, i32>,
) -> HashSet<String> {
    let mut branches = HashSet::new();
    for vehicle in rules.tech_tree.all() {
        if vehicle.kind != VehicleKind::Research {
            continue;
        }
        let status = statuses.get(&vehicle.name).copied();
        if status == Some(VehicleStatus::CAN_RESEARCH) || status == Some(VehicleStatus::LOCKED) {
            branches.insert(format!("{}/{}", vehicle.country, vehicle.vehicle_type));
        }
    }
    branches
}

// ---------------------------------------------------------------------------------------
// Research efficiency (rank.blk + research-efficiency dataset)
// ---------------------------------------------------------------------------------------

const DIFF_CODE: [usize; 3] = [0, 1, 2];
const TOP_VEHICLE_MRANK_STEPS: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResearchEfficiencyTerms {
    pub child_bonus_percent: f64,
    pub rank_diff_penalty_percent: f64,
}

pub struct ResearchEfficiency<'a> {
    data: &'a crate::datasets::ResearchEfficiencyData,
    tree: &'a TechTree,
    top_vehicles: HashSet<String>,
}

impl<'a> ResearchEfficiency<'a> {
    pub fn new(data: &'a crate::datasets::ResearchEfficiencyData, tree: &'a TechTree) -> Self {
        let top_vehicles = top_vehicles_of(&data.line_ends, tree);
        Self {
            data,
            tree,
            top_vehicles,
        }
    }

    pub fn daily_bonus_battles(&self) -> i64 {
        self.data.nation_bonus_daily_battles
    }

    /// Predecessor bonus or rank penalty of RP earned in `played` and invested into `researched`.
    pub fn terms_for(
        &self,
        played: &TreeVehicle,
        researched: &TreeVehicle,
        difficulty: crate::datasets::EconomyDifficulty,
    ) -> ResearchEfficiencyTerms {
        if researched.requires.as_deref() == Some(played.name.as_str()) {
            let index = DIFF_CODE[difficulty as usize];
            return ResearchEfficiencyTerms {
                child_bonus_percent: self
                    .data
                    .child_bonus_percent
                    .get(index)
                    .copied()
                    .unwrap_or(0.0)
                    .max(0.0),
                rank_diff_penalty_percent: 0.0,
            };
        }
        let diff = researched.rank - played.rank;
        if diff < 0 && played.kind.is_premium_like() {
            return ResearchEfficiencyTerms {
                child_bonus_percent: 0.0,
                rank_diff_penalty_percent: 0.0,
            };
        }
        let series = if diff >= 0 {
            &self.data.higher_rank_penalty_percent
        } else {
            &self.data.lower_rank_penalty_percent
        };
        let index = (diff.unsigned_abs() as usize).min(series.len().saturating_sub(1));
        let percent = series.get(index).copied().unwrap_or(0.0);
        ResearchEfficiencyTerms {
            child_bonus_percent: 0.0,
            rank_diff_penalty_percent: percent.max(0.0),
        }
    }

    /// The Vehicle Research Bonus percent for researching `researched`, given owned vehicles.
    pub fn nation_bonus_percent(&self, researched: &TreeVehicle, owned: &HashSet<String>) -> f64 {
        let has_top = self.top_vehicles.iter().any(|name| {
            owned.contains(name)
                && self
                    .tree
                    .vehicle(name)
                    .is_some_and(|vehicle| vehicle.vehicle_type == researched.vehicle_type)
        });
        if !has_top {
            return 0.0;
        }
        self.data
            .nation_bonus_percent
            .get(researched.vehicle_type)
            .and_then(|ranks| ranks.get(&researched.rank))
            .copied()
            .unwrap_or(0.0)
    }
}

fn top_vehicles_of(line_ends: &[String], tree: &TechTree) -> HashSet<String> {
    let highest_rank: HashMap<String, i32> = tree
        .branches()
        .into_iter()
        .map(|branch| {
            (
                format!("{}/{}", branch.country, branch.vehicle_type),
                branch.highest_rank,
            )
        })
        .collect();
    let mut highest_mrank: HashMap<String, i32> = HashMap::new();
    for vehicle in tree.all() {
        if !vehicle.in_tech_tree || matches!(vehicle.kind, VehicleKind::Hidden | VehicleKind::Part)
        {
            continue;
        }
        let key = format!("{}/{}", vehicle.country, vehicle.vehicle_type);
        let entry = highest_mrank.entry(key).or_insert(0);
        *entry = (*entry).max(max_mrank(vehicle));
    }
    let mut top = HashSet::new();
    for name in line_ends {
        let Some(vehicle) = tree.vehicle(name) else {
            continue;
        };
        if vehicle.kind != VehicleKind::Research {
            continue;
        }
        let key = format!("{}/{}", vehicle.country, vehicle.vehicle_type);
        if vehicle.rank != highest_rank.get(&key).copied().unwrap_or(0) {
            continue;
        }
        if max_mrank(vehicle)
            < highest_mrank.get(&key).copied().unwrap_or(0) - TOP_VEHICLE_MRANK_STEPS
        {
            continue;
        }
        top.insert(name.clone());
    }
    top
}

/// The highest economic rank of a vehicle over all game modes.
fn max_mrank(vehicle: &TreeVehicle) -> i32 {
    [
        vehicle.economic_rank_arcade,
        vehicle.economic_rank_historical,
        vehicle.economic_rank_simulation,
        vehicle.economic_rank_tank_historical.unwrap_or(0),
        vehicle.economic_rank_tank_simulation.unwrap_or(0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
}

/// The vehicle to research among the branch's researchable candidates.
pub fn pick_research_target<'a>(
    candidates: &[&'a TreeVehicle],
    tuning: &ResearchTuning,
    previous_unit_name: &str,
) -> Option<&'a TreeVehicle> {
    if tuning.prefer_line_successor && !previous_unit_name.is_empty() {
        let successors: Vec<&TreeVehicle> = candidates
            .iter()
            .copied()
            .filter(|vehicle| vehicle.requires.as_deref() == Some(previous_unit_name))
            .collect();
        if !successors.is_empty() {
            return pick_by_order(successors, tuning.auto_target_pick);
        }
    }
    pick_by_order(candidates.to_vec(), tuning.auto_target_pick)
}

fn pick_by_order(mut vehicles: Vec<&TreeVehicle>, pick: AutoTargetPick) -> Option<&TreeVehicle> {
    match pick {
        AutoTargetPick::TreeOrder => vehicles.sort_by_key(|vehicle| vehicle.tree_order),
        AutoTargetPick::HighestRank => {
            vehicles.sort_by(|a, b| b.rank.cmp(&a.rank).then_with(|| points_then_tree(a, b)))
        }
        AutoTargetPick::LowestRank => {
            vehicles.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| points_then_tree(a, b)))
        }
    }
    vehicles.into_iter().next()
}

fn points_then_tree(a: &TreeVehicle, b: &TreeVehicle) -> std::cmp::Ordering {
    a.research_points
        .cmp(&b.research_points)
        .then_with(|| a.tree_order.cmp(&b.tree_order))
}

// ---------------------------------------------------------------------------------------
// Choosing a research target, converting and moving research points
// ---------------------------------------------------------------------------------------

pub fn choose_research_target(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    vehicle_name: &str,
    type_id: i64,
) -> RuleOutcome {
    let Some(vehicle) = rules.tech_tree.vehicle(vehicle_name) else {
        return Err(Refusal::BadParams);
    };
    if vehicle_type_by_id(type_id) != Some(vehicle.vehicle_type) {
        return Err(Refusal::BadParams);
    }
    if current_status(profile, rules, vehicle_name) != Some(VehicleStatus::CAN_RESEARCH) {
        return Err(Refusal::NotAvailable);
    }
    set_research_target(
        profile,
        &vehicle.country,
        vehicle.vehicle_type,
        &vehicle.name,
    );
    set_finished_research(profile, &vehicle.country, vehicle.vehicle_type, "");
    Ok(())
}

pub fn dismiss_finished_research(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    country: &str,
    type_id: i64,
) -> RuleOutcome {
    let Some(vehicle_type) = vehicle_type_by_id(type_id) else {
        return Err(Refusal::BadParams);
    };
    if !rules.tech_tree.has_country(country) {
        return Err(Refusal::BadParams);
    }
    set_finished_research(profile, country, vehicle_type, "");
    Ok(())
}

pub fn convert_free_research_points(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    vehicle_name: &str,
    requested: i64,
) -> RuleOutcome {
    let Some(vehicle) = rules.tech_tree.vehicle(vehicle_name) else {
        return Err(Refusal::BadParams);
    };
    if requested <= 0 {
        return Err(Refusal::BadParams);
    }
    if current_status(profile, rules, vehicle_name) != Some(VehicleStatus::CAN_RESEARCH) {
        return Err(Refusal::NotAvailable);
    }
    let amount =
        requested.min(vehicle.research_points - research_points_of(profile, &vehicle.name));
    let rate = rules.research_points_per_golden_eagle.max(1);
    let golden_eagles = (amount + rate - 1) / rate;
    if free_research_points(profile) < amount {
        return Err(Refusal::NotEnoughResearchPoints);
    }
    if balance_of(profile).golden_eagles < golden_eagles {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(
        profile,
        Price {
            silver_lions: 0,
            golden_eagles,
        },
    );
    spend_free_research_points(profile, amount);
    add_research_points(profile, vehicle, amount);
    Ok(())
}

pub fn move_excess_exp_to_unit(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    vehicle_name: &str,
) -> RuleOutcome {
    let Some(vehicle) = rules.tech_tree.vehicle(vehicle_name) else {
        return Err(Refusal::BadParams);
    };
    if current_status(profile, rules, vehicle_name) != Some(VehicleStatus::CAN_RESEARCH) {
        return Err(Refusal::NotAvailable);
    }
    let available = branch_excess_rp(profile, &vehicle.country, vehicle.vehicle_type);
    let before = research_points_of(profile, &vehicle.name);
    let needed = (vehicle.research_points - before).max(0);
    let moved = available.min(needed);
    if moved <= 0 {
        return Ok(());
    }
    let remaining = available - moved;
    set_branch_excess_rp(profile, &vehicle.country, vehicle.vehicle_type, remaining);
    set_research_points(profile, &vehicle.name, before + moved);
    if before + moved >= vehicle.research_points {
        set_research_target(profile, &vehicle.country, vehicle.vehicle_type, "");
        set_finished_research(
            profile,
            &vehicle.country,
            vehicle.vehicle_type,
            if remaining > 0 { "" } else { &vehicle.name },
        );
    } else {
        set_research_target(
            profile,
            &vehicle.country,
            vehicle.vehicle_type,
            &vehicle.name,
        );
        set_finished_research(profile, &vehicle.country, vehicle.vehicle_type, "");
    }
    Ok(())
}

pub fn add_research_points(profile: &mut BlkBlock, vehicle: &TreeVehicle, amount: i64) {
    let before = research_points_of(profile, &vehicle.name);
    set_research_points(profile, &vehicle.name, before + amount);
    let finished = before < vehicle.research_points && before + amount >= vehicle.research_points;
    if finished && research_target(profile, &vehicle.country, vehicle.vehicle_type) == vehicle.name
    {
        set_research_target(profile, &vehicle.country, vehicle.vehicle_type, "");
        set_finished_research(
            profile,
            &vehicle.country,
            vehicle.vehicle_type,
            &vehicle.name,
        );
    }
}

// ---------------------------------------------------------------------------------------
// Buying vehicles and crew slots
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehicleDiscount {
    pub percent: i64,
    /// The active item that gives it.
    pub uid: Option<String>,
}

fn vehicle_discount(profile: &BlkBlock, vehicle: &TreeVehicle) -> VehicleDiscount {
    let mut best = VehicleDiscount {
        percent: 0,
        uid: None,
    };
    for uid in active_uids(profile, "itemActiveDiscounts") {
        let Some(record) = item_record(profile, &uid) else {
            continue;
        };
        let Some(category) =
            find_block(record, "discountsDesc").and_then(|desc| find_block(desc, "buy"))
        else {
            continue;
        };
        let percent = percent_for(category, vehicle);
        if percent > best.percent {
            best = VehicleDiscount {
                percent,
                uid: Some(uid),
            };
        }
    }
    best
}

fn discounted_price(price: Price, percent: i64) -> Price {
    if percent <= 0 {
        return price;
    }
    Price {
        silver_lions: cut(price.silver_lions, percent),
        golden_eagles: cut(price.golden_eagles, percent),
    }
}

fn cut(amount: i64, percent: i64) -> i64 {
    (amount - (amount * percent) / 100).max(0)
}

fn percent_for(category: &BlkBlock, vehicle: &TreeVehicle) -> i64 {
    let premium = vehicle.golden_eagles > 0;
    let suffix = if premium { "_premium" } else { "" };
    let mut keys: Vec<String> = vec!["all".to_string()];
    if premium {
        keys.push("all_premium".to_string());
    }
    if vehicle.rank > 0 {
        keys.push(format!("rank{}{}", vehicle.rank, suffix));
    }
    keys.push(vehicle.country.clone());
    if premium {
        keys.push(format!("{}_premium", vehicle.country));
    }
    if vehicle.rank > 0 {
        keys.push(format!(
            "{}_rank{}{}",
            vehicle.country, vehicle.rank, suffix
        ));
    }
    let mut percent = 0;
    for key in &keys {
        if let Some(value) = found(category, key) {
            percent = value;
        }
    }
    find_block(category, "aircrafts")
        .and_then(|by_vehicle| found(by_vehicle, &vehicle.name))
        .unwrap_or(percent)
}

fn found(block: &BlkBlock, key: &str) -> Option<i64> {
    match block
        .params
        .iter()
        .find(|param| param.name == key)
        .map(|param| &param.value)
    {
        Some(BlkValue::Int(value)) if *value >= 0 => Some(i64::from(*value)),
        _ => None,
    }
}

fn record_discount_use(profile: &mut BlkBlock, uid: &str) {
    let Some(record) = item_record_mut(profile, uid) else {
        return;
    };
    let used = int_field(record, "purchasesCount").unwrap_or(0) + 1;
    let allowed = int_field(record, "purchasesMaxCount").unwrap_or(0);
    if allowed > 0 && used >= allowed {
        remove_item(profile, uid);
        return;
    }
    set_int(record, "purchasesCount", used as i32);
}

pub fn buy_vehicle(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    vehicle_name: &str,
    offered: Price,
) -> RuleOutcome {
    let Some(vehicle) = rules.tech_tree.vehicle(vehicle_name) else {
        return Err(Refusal::BadParams);
    };
    if current_status(profile, rules, vehicle_name) != Some(VehicleStatus::CAN_BUY) {
        return Err(Refusal::NotAvailable);
    }
    let discount = vehicle_discount(profile, vehicle);
    let price = discounted_price(
        Price {
            silver_lions: vehicle.silver_lions,
            golden_eagles: vehicle.golden_eagles,
        },
        discount.percent,
    );
    if offered.silver_lions != price.silver_lions || offered.golden_eagles != price.golden_eagles {
        return Err(Refusal::PriceChanged);
    }
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    if let Some(uid) = &discount.uid {
        record_discount_use(profile, uid);
    }
    add_owned_vehicle(profile, &vehicle.name);
    for part in &vehicle.parts {
        add_owned_vehicle(profile, part);
    }
    Ok(())
}

pub fn buy_crew_slot(
    profile: &mut BlkBlock,
    rules: &ResearchRules<'_>,
    country: &str,
) -> RuleOutcome {
    if !rules.tech_tree.has_country(country) {
        return Err(Refusal::BadParams);
    }
    let count = crew_count_of(profile, country);
    let Some(Some(price)) = rules.crew_slot_prices.get(count) else {
        return Err(Refusal::NotAvailable);
    };
    let price = Price {
        silver_lions: price.silver_lions,
        golden_eagles: price.golden_eagles,
    };
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    add_crew(profile, country);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datasets::CatalogueVehicle;

    fn vehicle(
        name: &str,
        country: &str,
        class: &str,
        rank: i32,
        rp: i64,
        requires: Option<&str>,
    ) -> CatalogueVehicle {
        CatalogueVehicle {
            name: name.to_string(),
            country: country.to_string(),
            unit_class: class.to_string(),
            rank,
            requires: requires.map(str::to_string),
            research_points: rp,
            silver_lions: 1000,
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
            economic_rank: 0,
            economic_rank_arcade: 0,
            economic_rank_historical: 0,
            economic_rank_simulation: 0,
            economic_rank_tank_historical: None,
            economic_rank_tank_simulation: None,
        }
    }

    fn rules_fixture(_tree: &TechTree) -> (EraRequirements, Vec<Option<CrewSlotPrice>>) {
        (
            EraRequirements::new(),
            vec![Some(CrewSlotPrice {
                silver_lions: 500,
                golden_eagles: 0,
            })],
        )
    }

    #[test]
    fn vehicle_types_follow_the_client_tables() {
        assert_eq!(vehicle_type_of_class("exp_fighter"), Some("Aircraft"));
        assert_eq!(vehicle_type_of_class("exp_SPAA"), Some("Tank"));
        assert_eq!(vehicle_type_of_class("exp_helicopter"), Some("Helicopter"));
        assert_eq!(vehicle_type_of_class("nonsense"), None);
        assert_eq!(vehicle_type_by_id(2), Some("Ship"));
        assert_eq!(vehicle_type_by_id(7), None);
        assert_eq!(vehicle_type_of_branch("aviation"), Some("Aircraft"));
    }

    #[test]
    fn statuses_chain_through_previous_vehicles() {
        let mut catalogue = vec![
            vehicle("a", "country_usa", "exp_fighter", 1, 100, None),
            vehicle("b", "country_usa", "exp_fighter", 1, 100, Some("a")),
            vehicle("prem", "country_usa", "exp_fighter", 1, 0, None),
        ];
        catalogue[2].golden_eagles = 500;
        let tree = TechTree::new(&catalogue);
        let mut profile = BlkBlock::new("");
        crate::profile::open_ranks_up_to(&mut profile, "country_usa", "Aircraft", 1);
        let owned: HashSet<String> = HashSet::new();
        let earned: HashSet<String> = HashSet::new();
        let statuses = vehicle_statuses(&profile, &owned, &earned, &tree);
        assert_eq!(statuses.get("a"), Some(&VehicleStatus::CAN_RESEARCH));
        assert_eq!(statuses.get("b"), Some(&VehicleStatus::LOCKED));
        assert_eq!(statuses.get("prem"), Some(&VehicleStatus::CAN_BUY));
        let mut owned2 = owned.clone();
        owned2.insert("a".to_string());
        let statuses = vehicle_statuses(&profile, &owned2, &earned, &tree);
        assert_eq!(statuses.get("b"), Some(&VehicleStatus::CAN_RESEARCH));
    }

    #[test]
    fn a_new_research_target_is_picked_by_rank() {
        let mut catalogue = vec![
            vehicle("low", "country_usa", "exp_fighter", 1, 100, None),
            vehicle("high", "country_usa", "exp_fighter", 2, 100, None),
        ];
        catalogue[0].tree_order = 0;
        catalogue[1].tree_order = 1;
        let tree = TechTree::new(&catalogue);
        let candidates: Vec<&TreeVehicle> = tree.all().collect();
        let tuning = ResearchTuning::default();
        assert_eq!(
            pick_research_target(&candidates, &tuning, "").unwrap().name,
            "high"
        );
        let tuning = ResearchTuning {
            prefer_line_successor: true,
            auto_target_pick: AutoTargetPick::LowestRank,
        };
        assert_eq!(
            pick_research_target(&candidates, &tuning, "").unwrap().name,
            "low"
        );
    }

    #[test]
    fn converting_free_research_points_checks_points_and_gold() {
        let catalogue = vec![vehicle("a", "country_usa", "exp_fighter", 1, 100, None)];
        let tree = TechTree::new(&catalogue);
        let (eras, slots) = rules_fixture(&tree);
        let rules = ResearchRules {
            tech_tree: &tree,
            era_requirements: &eras,
            vehicle_unlocks: &[],
            crew_slot_prices: &slots,
            research_points_per_golden_eagle: 45,
            tuning: ResearchTuning::default(),
        };
        let mut profile = BlkBlock::new("");
        crate::profile::open_ranks_up_to(&mut profile, "country_usa", "Aircraft", 1);
        crate::profile::set_golden_eagles(&mut profile, 10);
        crate::profile_rules::add_free_research_points(&mut profile, 500);
        assert_eq!(
            convert_free_research_points(&mut profile, &rules, "a", 90),
            Ok(())
        );
        assert_eq!(research_points_of(&profile, "a"), 90);
        assert_eq!(crate::profile::golden_eagles(&profile), 8);
        assert_eq!(crate::profile_rules::free_research_points(&profile), 410);
        // Asking for more than the vehicle still needs cuts the amount down to what is left.
        assert_eq!(
            convert_free_research_points(&mut profile, &rules, "a", 100),
            Ok(())
        );
        assert_eq!(research_points_of(&profile, "a"), 100);
        assert_eq!(crate::profile::golden_eagles(&profile), 7);
        assert_eq!(crate::profile_rules::free_research_points(&profile), 400);
        assert_eq!(
            convert_free_research_points(&mut profile, &rules, "a", 1),
            Err(Refusal::NotAvailable)
        );
    }

    #[test]
    fn buying_a_vehicle_checks_the_offered_price() {
        let catalogue = vec![vehicle("a", "country_usa", "exp_fighter", 1, 100, None)];
        let tree = TechTree::new(&catalogue);
        let (eras, slots) = rules_fixture(&tree);
        let rules = ResearchRules {
            tech_tree: &tree,
            era_requirements: &eras,
            vehicle_unlocks: &[],
            crew_slot_prices: &slots,
            research_points_per_golden_eagle: 45,
            tuning: ResearchTuning::default(),
        };
        let mut profile = BlkBlock::new("");
        crate::profile::open_ranks_up_to(&mut profile, "country_usa", "Aircraft", 1);
        crate::profile_rules::set_research_points(&mut profile, "a", 100);
        crate::profile::set_silver_lions(&mut profile, 5000);
        let wrong = Price {
            silver_lions: 999,
            golden_eagles: 0,
        };
        assert_eq!(
            buy_vehicle(&mut profile, &rules, "a", wrong),
            Err(Refusal::PriceChanged)
        );
        let right = Price {
            silver_lions: 1000,
            golden_eagles: 0,
        };
        assert_eq!(buy_vehicle(&mut profile, &rules, "a", right), Ok(()));
        assert!(crate::profile::owns_vehicle(&profile, "a"));
        assert_eq!(crate::profile::silver_lions(&profile), 4000);
    }
}
