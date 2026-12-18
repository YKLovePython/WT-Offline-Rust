//! Profile document rules shared by the rules layer: money, research state, crew skills,
//! items, modifications, weapons and per-vehicle state.
//!
//! Every function works on the profile BLK in place and follows the field names the game's
//! own profile serializer reads and writes. Ported from WT-Offline
//! `apps/server/src/profile/profile-*.ts` (AGPL-3.0-or-later).

use wt_blk::{
    ensure_block, find_block, find_block_mut, find_param, set_param, BlkBlock, BlkParam, BlkValue,
};

use crate::profile::{
    bool_field, crew_country, int_field, set_bool, set_int, set_int64, set_string, string_field,
};

pub const GOLD_MAX: i64 = i32::MAX as i64;

// ---------------------------------------------------------------------------------------
// Money
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Balance {
    pub silver_lions: i64,
    pub golden_eagles: i64,
    pub gjn_cents: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Price {
    pub silver_lions: i64,
    pub golden_eagles: i64,
}

pub fn balance_of(profile: &BlkBlock) -> Balance {
    Balance {
        silver_lions: crate::profile::silver_lions(profile),
        golden_eagles: crate::profile::golden_eagles(profile) as i64,
        gjn_cents: int_field(profile, "gjnBalanceCents").unwrap_or(0),
    }
}

pub fn can_afford(profile: &BlkBlock, price: Price) -> bool {
    let balance = balance_of(profile);
    balance.silver_lions >= price.silver_lions && balance.golden_eagles >= price.golden_eagles
}

/// Pay a price the player can afford: silver lions count as spent, golden eagles leave the
/// balance. Returns `false` (and changes nothing) when the player cannot afford it.
pub fn pay(profile: &mut BlkBlock, price: Price) -> bool {
    if price.silver_lions < 0
        || price.golden_eagles < 0
        || price.golden_eagles > GOLD_MAX
        || !can_afford(profile, price)
    {
        return false;
    }
    if price.silver_lions > 0 {
        let spent = int_field(profile, "warpointsNeg").unwrap_or(0);
        set_int64(profile, "warpointsNeg", spent + price.silver_lions);
    }
    if price.golden_eagles > 0 {
        let gold = int_field(profile, "goldBalance").unwrap_or(0);
        set_int(profile, "goldBalance", (gold - price.golden_eagles) as i32);
    }
    true
}

// ---------------------------------------------------------------------------------------
// Research targets and banked excess research points
// ---------------------------------------------------------------------------------------

const RESEARCH_UNITS: &str = "researchUnits";
const DEST_TYPE_PREFIX: &str = "destTypeRP";

pub fn research_target(profile: &BlkBlock, country: &str, vehicle_type: &str) -> String {
    country_field(profile, country, &format!("currUnit{vehicle_type}"))
}

pub fn set_research_target(
    profile: &mut BlkBlock,
    country: &str,
    vehicle_type: &str,
    vehicle: &str,
) {
    set_country_field(
        profile,
        country,
        &format!("currUnit{vehicle_type}"),
        vehicle,
    );
}

pub fn finished_research(profile: &BlkBlock, country: &str, vehicle_type: &str) -> String {
    country_field(profile, country, &format!("prevUnit{vehicle_type}"))
}

pub fn set_finished_research(
    profile: &mut BlkBlock,
    country: &str,
    vehicle_type: &str,
    vehicle: &str,
) {
    set_country_field(
        profile,
        country,
        &format!("prevUnit{vehicle_type}"),
        vehicle,
    );
}

pub fn branch_excess_rp(profile: &BlkBlock, country: &str, vehicle_type: &str) -> i64 {
    let units = find_block(profile, RESEARCH_UNITS);
    let block = units.and_then(|units| find_block(units, country));
    block
        .and_then(|block| int_field(block, &format!("exp{vehicle_type}")))
        .unwrap_or(0)
        .max(0)
}

pub fn set_branch_excess_rp(
    profile: &mut BlkBlock,
    country: &str,
    vehicle_type: &str,
    amount: i64,
) {
    let country_block = ensure_block(ensure_block(profile, RESEARCH_UNITS), country);
    set_int64(country_block, &format!("exp{vehicle_type}"), amount.max(0));
}

pub fn destination_rp_domain(
    profile: &BlkBlock,
    country: &str,
    source_domain: &str,
) -> Option<String> {
    let units = find_block(profile, RESEARCH_UNITS)?;
    let block = find_block(units, country)?;
    let raw = string_field(block, &format!("{DEST_TYPE_PREFIX}{source_domain}"))?;
    if raw.is_empty() || raw == source_domain || !is_vehicle_type(raw) {
        return None;
    }
    Some(raw.to_string())
}

pub fn set_destination_rp_domain(
    profile: &mut BlkBlock,
    country: &str,
    source_domain: &str,
    destination_domain: Option<&str>,
) {
    let country_block = ensure_block(ensure_block(profile, RESEARCH_UNITS), country);
    let name = format!("{DEST_TYPE_PREFIX}{source_domain}");
    country_block.params.retain(|param| param.name != name);
    if let Some(destination) = destination_domain {
        if destination != source_domain {
            set_string(country_block, &name, destination);
        }
    }
}

fn is_vehicle_type(name: &str) -> bool {
    crate::research::VEHICLE_TYPES.contains(&name)
}

fn country_field(profile: &BlkBlock, country: &str, name: &str) -> String {
    find_block(profile, RESEARCH_UNITS)
        .and_then(|units| find_block(units, country))
        .and_then(|block| string_field(block, name))
        .unwrap_or("")
        .to_string()
}

fn set_country_field(profile: &mut BlkBlock, country: &str, name: &str, vehicle: &str) {
    let block = ensure_block(ensure_block(profile, RESEARCH_UNITS), country);
    set_string(block, name, vehicle);
}

// ---------------------------------------------------------------------------------------
// Vehicle research points (`unitResearch`)
// ---------------------------------------------------------------------------------------

const UNIT_RESEARCH: &str = "unitResearch";
const UNIT_STATUS: &str = "unitStatus";
const RESEARCH_POINTS: &str = "exp";

pub fn research_points_of(profile: &BlkBlock, vehicle: &str) -> i64 {
    unit_research_entry(profile, vehicle)
        .and_then(|entry| int_field(entry, RESEARCH_POINTS))
        .unwrap_or(0)
}

pub fn set_research_points(profile: &mut BlkBlock, vehicle: &str, amount: i64) {
    let entry = ensure_block(ensure_block(profile, UNIT_RESEARCH), vehicle);
    set_int64(entry, RESEARCH_POINTS, amount);
}

pub fn set_vehicle_status(profile: &mut BlkBlock, vehicle: &str, status: i32) {
    let entry = ensure_block(ensure_block(profile, UNIT_RESEARCH), vehicle);
    set_int(entry, UNIT_STATUS, status);
}

pub fn remove_vehicle_research(profile: &mut BlkBlock, vehicle: &str) {
    if let Some(block) = find_block_mut(profile, UNIT_RESEARCH) {
        block.blocks.retain(|entry| entry.name != vehicle);
    }
}

fn unit_research_entry<'a>(profile: &'a BlkBlock, vehicle: &str) -> Option<&'a BlkBlock> {
    find_block(profile, UNIT_RESEARCH).and_then(|block| find_block(block, vehicle))
}

// ---------------------------------------------------------------------------------------
// Free research points (`experience`, `converted`) and account rank experience
// ---------------------------------------------------------------------------------------

const EXPERIENCE: &str = "experience";
const OTHER_EARNED: [&str; 4] = ["experienceOffline", "valUnlocks", "presented", "valTrophy"];
const CONVERTED: &str = "converted";

pub fn player_experience(profile: &BlkBlock) -> i64 {
    std::iter::once(EXPERIENCE)
        .chain(OTHER_EARNED)
        .map(|name| int_field(profile, name).unwrap_or(0))
        .sum()
}

pub fn free_research_points(profile: &BlkBlock) -> i64 {
    player_experience(profile) - int_field(profile, CONVERTED).unwrap_or(0)
}

pub fn spend_free_research_points(profile: &mut BlkBlock, amount: i64) {
    let converted = int_field(profile, CONVERTED).unwrap_or(0);
    set_int64(profile, CONVERTED, converted + amount);
}

pub fn add_free_research_points(profile: &mut BlkBlock, amount: i64) {
    if amount > 0 {
        let earned = int_field(profile, EXPERIENCE).unwrap_or(0);
        set_int64(profile, EXPERIENCE, earned + amount);
    }
}

pub fn set_free_research_points(profile: &mut BlkBlock, amount: i64) {
    set_int64(profile, CONVERTED, player_experience(profile) - amount);
}

pub fn set_player_experience(profile: &mut BlkBlock, amount: i64) {
    let difference = amount - player_experience(profile);
    set_int64(
        profile,
        EXPERIENCE,
        int_field(profile, EXPERIENCE).unwrap_or(0) + difference,
    );
    set_int64(
        profile,
        CONVERTED,
        int_field(profile, CONVERTED).unwrap_or(0) + difference,
    );
}

// ---------------------------------------------------------------------------------------
// Crew skills
// ---------------------------------------------------------------------------------------

const MEMBER: &str = "crewMember_0";
const EARNED_POINTS: &str = "skillPointsStat";
const BOOKED_POINTS: &str = "skillPointsManualChanges";
const POINTS_SCALE: i64 = 100;
const AIRCRAFTS: &str = "aircrafts";
const TRAINED: &str = "trained";
const CURRENT: &str = "current";
const SPEC: &str = "spec";
const ACE_PROGRESS: &str = "expertToAceProgress";

pub fn skill_level(crew: &BlkBlock, page: &str, skill: &str) -> i64 {
    find_block(crew, page)
        .and_then(|page| find_block(page, MEMBER))
        .and_then(|member| int_field(member, skill))
        .unwrap_or(0)
}

pub fn set_skill_level(crew: &mut BlkBlock, page: &str, skill: &str, level: i64) {
    let member = ensure_block(ensure_block(crew, page), MEMBER);
    set_int64(member, skill, level);
}

/// Skill points as the player sees them.
pub fn skill_points(crew: &BlkBlock) -> i64 {
    (int_field(crew, EARNED_POINTS).unwrap_or(0) + int_field(crew, BOOKED_POINTS).unwrap_or(0))
        / POINTS_SCALE
}

pub fn add_skill_points(crew: &mut BlkBlock, points: i64) {
    let booked = int_field(crew, BOOKED_POINTS).unwrap_or(0);
    set_int64(crew, BOOKED_POINTS, booked + points * POINTS_SCALE);
}

pub fn add_earned_skill_points(crew: &mut BlkBlock, points: i64) {
    let earned = int_field(crew, EARNED_POINTS).unwrap_or(0);
    set_int64(crew, EARNED_POINTS, earned + points * POINTS_SCALE);
}

/// Battle skill points use whole-point results from a fractional vehicle multiplier.
pub fn add_earned_skill_points_f64(crew: &mut BlkBlock, points: f64) {
    let earned = int_field(crew, EARNED_POINTS).unwrap_or(0);
    let delta = (points * POINTS_SCALE as f64 + 0.5).floor() as i64;
    set_int64(crew, EARNED_POINTS, earned + delta);
}

pub fn is_trained_for(crew: &BlkBlock, vehicle: &str) -> bool {
    find_block(crew, AIRCRAFTS).is_some_and(|aircrafts| {
        aircrafts.params.iter().any(|param| {
            param.name == TRAINED
                && matches!(&param.value, BlkValue::String(value) if value.as_str() == Some(vehicle))
        })
    })
}

/// `(vehicle, spec)` pairs in order; a trained vehicle without a following spec has spec 0.
pub fn trained_pairs(crew: &BlkBlock) -> Vec<(String, i32)> {
    let mut pairs: Vec<(String, i32)> = Vec::new();
    let Some(aircrafts) = find_block(crew, AIRCRAFTS) else {
        return pairs;
    };
    for param in &aircrafts.params {
        if param.name == TRAINED {
            if let BlkValue::String(value) = &param.value {
                if let Some(vehicle) = value.as_str() {
                    pairs.push((vehicle.to_string(), 0));
                }
            }
        } else if param.name == SPEC {
            if let (BlkValue::Int(spec), Some(last)) = (&param.value, pairs.last_mut()) {
                last.1 = *spec;
            }
        }
    }
    pairs
}

pub fn specialization_of(crew: &BlkBlock, vehicle: &str) -> i32 {
    trained_pairs(crew)
        .into_iter()
        .find(|(trained, _)| trained == vehicle)
        .map(|(_, spec)| spec)
        .unwrap_or(0)
}

pub fn set_specialization(crew: &mut BlkBlock, vehicle: &str, spec: i32) {
    let pairs = trained_pairs(crew);
    let aircrafts = ensure_block(crew, AIRCRAFTS);
    let rest: Vec<BlkParam> = aircrafts
        .params
        .iter()
        .filter(|param| param.name != TRAINED && param.name != SPEC)
        .cloned()
        .collect();
    let mut params = Vec::with_capacity(pairs.len() * 2 + rest.len());
    for (trained, current_spec) in pairs {
        let value = if trained == vehicle {
            spec
        } else {
            current_spec
        };
        params.push(BlkParam::new(TRAINED, BlkValue::String(trained.into())));
        params.push(BlkParam::new(SPEC, BlkValue::Int(value)));
    }
    params.extend(rest);
    aircrafts.params = params;
}

pub fn expert_to_ace_rp(crew: &BlkBlock, vehicle: &str) -> i64 {
    find_block(crew, ACE_PROGRESS)
        .and_then(|progress| int_field(progress, vehicle))
        .unwrap_or(0)
}

pub fn add_expert_to_ace_rp(crew: &mut BlkBlock, vehicle: &str, delta_rp: i64, max_rp: i64) {
    if delta_rp <= 0 || max_rp <= 0 {
        return;
    }
    let current = expert_to_ace_rp(crew, vehicle);
    let next = max_rp.min((current + delta_rp).max(0));
    if next != current {
        let progress = ensure_block(crew, ACE_PROGRESS);
        set_int(progress, vehicle, next as i32);
    }
}

pub fn clear_expert_to_ace_rp(crew: &mut BlkBlock, vehicle: &str) {
    let Some(index) = crew
        .blocks
        .iter()
        .position(|block| block.name == ACE_PROGRESS)
    else {
        return;
    };
    crew.blocks[index]
        .params
        .retain(|param| param.name != vehicle);
    if crew.blocks[index].params.is_empty() && crew.blocks[index].blocks.is_empty() {
        crew.blocks.remove(index);
    }
}

// ---------------------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------------------

const ITEMS: &str = "items";
const ACTIVE_UID: &str = "itemUID";
pub const ACTIVE_LISTS: [&str; 3] = [
    "itemActiveBoosters",
    "itemActiveDiscounts",
    "itemActiveWagers",
];

pub fn item_record<'a>(profile: &'a BlkBlock, uid: &str) -> Option<&'a BlkBlock> {
    find_block(profile, ITEMS).and_then(|items| find_block(items, uid))
}

pub fn item_record_mut<'a>(profile: &'a mut BlkBlock, uid: &str) -> Option<&'a mut BlkBlock> {
    find_block_mut(profile, ITEMS).and_then(|items| find_block_mut(items, uid))
}

pub fn remove_item(profile: &mut BlkBlock, uid: &str) {
    if let Some(items) = find_block_mut(profile, ITEMS) {
        items.blocks.retain(|record| record.name != uid);
    }
    for list in ACTIVE_LISTS {
        deactivate(profile, list, uid);
    }
}

pub fn active_uids(profile: &BlkBlock, list: &str) -> Vec<String> {
    find_block(profile, list)
        .map(|block| {
            block
                .params
                .iter()
                .filter(|param| param.name == ACTIVE_UID)
                .filter_map(|param| match &param.value {
                    BlkValue::String(value) => value.as_str().map(str::to_string),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn activate(profile: &mut BlkBlock, list: &str, uid: &str) {
    if active_uids(profile, list)
        .iter()
        .any(|active| active == uid)
    {
        return;
    }
    ensure_block(profile, list)
        .params
        .push(BlkParam::new(ACTIVE_UID, BlkValue::String(uid.into())));
}

pub fn deactivate(profile: &mut BlkBlock, list: &str, uid: &str) {
    if let Some(block) = find_block_mut(profile, list) {
        block.params.retain(|param| {
            !(param.name == ACTIVE_UID
                && matches!(&param.value, BlkValue::String(value) if value.as_str() == Some(uid)))
        });
    }
}

// ---------------------------------------------------------------------------------------
// Modifications, weapons and modification research
// ---------------------------------------------------------------------------------------

const MODIFICATIONS: &str = "modifications";
const WEAPONS: &str = "weapons";
const MODS_RESEARCH: &str = "modsResearch";
const STATUS: &str = "modStatus";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModificationRecord {
    pub silver_lions_spent: i64,
    pub golden_eagles_spent: i64,
    pub enabled: bool,
    pub count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponRecord {
    pub silver_lions_spent: i64,
    pub golden_eagles_spent: i64,
    pub count: i64,
}

pub fn record_name(vehicle: &str, modification: &str) -> String {
    format!("{vehicle}_{modification}")
}

pub fn modification_record(
    profile: &BlkBlock,
    vehicle: &str,
    modification: &str,
) -> Option<ModificationRecord> {
    let record = find_block(profile, MODIFICATIONS)
        .and_then(|block| find_block(block, &record_name(vehicle, modification)))?;
    Some(ModificationRecord {
        silver_lions_spent: int_field(record, "wpSpent").unwrap_or(0),
        golden_eagles_spent: int_field(record, "goldSpent").unwrap_or(0),
        enabled: bool_field(record, "enabled").unwrap_or(true),
        count: int_field(record, "count").unwrap_or(0),
    })
}

pub fn owns_modification(profile: &BlkBlock, vehicle: &str, modification: &str) -> bool {
    modification_record(profile, vehicle, modification).is_some()
}

pub fn write_modification_record(
    profile: &mut BlkBlock,
    vehicle: &str,
    modification: &str,
    record: ModificationRecord,
) {
    let block = ensure_block(
        ensure_block(profile, MODIFICATIONS),
        &record_name(vehicle, modification),
    );
    block.params = ordered_modification_params(record);
}

pub fn ordered_modification_params(record: ModificationRecord) -> Vec<BlkParam> {
    let mut params = Vec::new();
    if record.silver_lions_spent != 0 {
        params.push(BlkParam::new(
            "wpSpent",
            BlkValue::Int(record.silver_lions_spent as i32),
        ));
    }
    if record.golden_eagles_spent != 0 {
        params.push(BlkParam::new(
            "goldSpent",
            BlkValue::Int(record.golden_eagles_spent as i32),
        ));
    }
    if !record.enabled {
        params.push(BlkParam::new("enabled", BlkValue::Bool(false)));
    }
    if record.count != 0 {
        params.push(BlkParam::new("count", BlkValue::Int64(record.count)));
    }
    params
}

pub fn weapon_record(profile: &BlkBlock, vehicle: &str, weapon: &str) -> Option<WeaponRecord> {
    let record = find_block(profile, WEAPONS)
        .and_then(|block| find_block(block, &format!("{vehicle}_{weapon}")))?;
    Some(WeaponRecord {
        silver_lions_spent: int_field(record, "wpSpent").unwrap_or(0),
        golden_eagles_spent: int_field(record, "goldSpent").unwrap_or(0),
        count: int_field(record, "count").unwrap_or(0),
    })
}

pub fn write_weapon_record(
    profile: &mut BlkBlock,
    vehicle: &str,
    weapon: &str,
    record: WeaponRecord,
) {
    let block = ensure_block(
        ensure_block(profile, WEAPONS),
        &format!("{vehicle}_{weapon}"),
    );
    let mut params = Vec::new();
    if record.silver_lions_spent != 0 {
        params.push(BlkParam::new(
            "wpSpent",
            BlkValue::Int(record.silver_lions_spent as i32),
        ));
    }
    if record.golden_eagles_spent != 0 {
        params.push(BlkParam::new(
            "goldSpent",
            BlkValue::Int(record.golden_eagles_spent as i32),
        ));
    }
    if record.count != 0 {
        params.push(BlkParam::new("count", BlkValue::Int64(record.count)));
    }
    block.params = params;
}

pub fn module_research_points(profile: &BlkBlock, vehicle: &str, modification: &str) -> i64 {
    module_research_entry(profile, vehicle, modification)
        .and_then(|entry| int_field(entry, RESEARCH_POINTS))
        .unwrap_or(0)
}

pub fn module_status(profile: &BlkBlock, vehicle: &str, modification: &str) -> i32 {
    module_research_entry(profile, vehicle, modification)
        .and_then(|entry| int_field(entry, STATUS))
        .map(|status| status as i32)
        .unwrap_or(1)
}

pub fn set_module_research(
    profile: &mut BlkBlock,
    vehicle: &str,
    modification: &str,
    research_points: i64,
    status: i32,
) {
    let entry = ensure_block(
        ensure_block(profile, MODS_RESEARCH),
        &record_name(vehicle, modification),
    );
    let mut params = Vec::new();
    if research_points != 0 {
        params.push(BlkParam::new(
            RESEARCH_POINTS,
            BlkValue::Int64(research_points),
        ));
    }
    params.push(BlkParam::new(STATUS, BlkValue::Int(status)));
    entry.params = params;
}

pub fn set_module_research_points(
    profile: &mut BlkBlock,
    vehicle: &str,
    modification: &str,
    amount: i64,
) {
    let status = module_status(profile, vehicle, modification);
    set_module_research(profile, vehicle, modification, amount, status);
}

pub fn set_module_status(profile: &mut BlkBlock, vehicle: &str, modification: &str, status: i32) {
    let points = module_research_points(profile, vehicle, modification);
    set_module_research(profile, vehicle, modification, points, status);
}

pub fn remove_module_research(profile: &mut BlkBlock, vehicle: &str, modification: &str) {
    let name = record_name(vehicle, modification);
    if let Some(block) = find_block_mut(profile, MODS_RESEARCH) {
        block.blocks.retain(|entry| entry.name != name);
    }
}

fn module_research_entry<'a>(
    profile: &'a BlkBlock,
    vehicle: &str,
    modification: &str,
) -> Option<&'a BlkBlock> {
    find_block(profile, MODS_RESEARCH)
        .and_then(|block| find_block(block, &record_name(vehicle, modification)))
}

// ---------------------------------------------------------------------------------------
// Per-vehicle state in `hangar/<vehicle>`
// ---------------------------------------------------------------------------------------

const HANGAR: &str = "hangar";
const FREE_REPAIRS: &str = "freeRepairs";

pub fn vehicle_field<'a>(profile: &'a BlkBlock, vehicle: &str, name: &str) -> Option<&'a BlkValue> {
    find_block(profile, HANGAR)
        .and_then(|hangar| find_block(hangar, vehicle))
        .and_then(|entry| find_param(entry, name))
        .map(|param| &param.value)
}

fn set_vehicle_field(profile: &mut BlkBlock, vehicle: &str, name: &str, value: BlkValue) {
    if let Some(entry) =
        find_block_mut(profile, HANGAR).and_then(|hangar| find_block_mut(hangar, vehicle))
    {
        set_param(entry, name, value);
    }
}

pub fn module_research_target(profile: &BlkBlock, vehicle: &str) -> String {
    match vehicle_field(profile, vehicle, "investMode") {
        Some(BlkValue::String(value)) => value.as_str().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

pub fn set_module_research_target(profile: &mut BlkBlock, vehicle: &str, modification: &str) {
    set_vehicle_field(
        profile,
        vehicle,
        "investMode",
        BlkValue::String(modification.into()),
    );
}

pub fn finished_module_research(profile: &BlkBlock, vehicle: &str) -> String {
    match vehicle_field(profile, vehicle, "investModePrev") {
        Some(BlkValue::String(value)) => value.as_str().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

pub fn set_finished_module_research(profile: &mut BlkBlock, vehicle: &str, modification: &str) {
    set_vehicle_field(
        profile,
        vehicle,
        "investModePrev",
        BlkValue::String(modification.into()),
    );
}

pub fn set_open_tier(profile: &mut BlkBlock, vehicle: &str, tier: i32) {
    set_vehicle_field(profile, vehicle, "tierNumber", BlkValue::Int(tier));
}

pub fn vehicle_excess_rp(profile: &BlkBlock, vehicle: &str) -> i64 {
    match vehicle_field(profile, vehicle, "excessExp") {
        Some(BlkValue::Int64(value)) => (*value).max(0),
        Some(BlkValue::Int(value)) => i64::from(*value).max(0),
        _ => 0,
    }
}

pub fn set_vehicle_excess_rp(profile: &mut BlkBlock, vehicle: &str, amount: i64) {
    set_vehicle_field(
        profile,
        vehicle,
        "excessExp",
        BlkValue::Int64(amount.max(0)),
    );
}

pub fn vehicle_spare_count(profile: &BlkBlock, vehicle: &str) -> i64 {
    match vehicle_field(profile, vehicle, "spareAircraftsCount") {
        Some(BlkValue::Int(value)) => i64::from(*value),
        _ => 0,
    }
}

pub fn set_vehicle_spare_count(profile: &mut BlkBlock, vehicle: &str, count: i64) {
    set_vehicle_field(
        profile,
        vehicle,
        "spareAircraftsCount",
        BlkValue::Int(count as i32),
    );
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleCondition {
    pub hp: f64,
    /// 1 arcade, 2 historical, 3 simulation.
    pub last_game_mode: i32,
}

pub fn vehicle_condition(profile: &BlkBlock, vehicle: &str) -> Option<VehicleCondition> {
    let entry = find_block(profile, HANGAR).and_then(|hangar| find_block(hangar, vehicle))?;
    let hp = match find_param(entry, "hp").map(|param| &param.value) {
        Some(BlkValue::Real(value)) => f64::from(*value).clamp(0.0, 1.0),
        Some(BlkValue::Int(value)) => f64::from(*value).clamp(0.0, 1.0),
        _ => 1.0,
    };
    let last_game_mode = match find_param(entry, "lastGameMode").map(|param| &param.value) {
        Some(BlkValue::Int(value)) if (1..=3).contains(value) => *value,
        _ => 1,
    };
    Some(VehicleCondition { hp, last_game_mode })
}

pub fn is_damaged(profile: &BlkBlock, vehicle: &str) -> bool {
    vehicle_condition(profile, vehicle).is_some_and(|condition| condition.hp < 1.0)
}

pub fn damaged_vehicles(profile: &BlkBlock) -> Vec<String> {
    find_block(profile, HANGAR)
        .map(|hangar| {
            hangar
                .blocks
                .iter()
                .filter_map(|entry| entry.name.as_str().map(str::to_string))
                .filter(|vehicle| is_damaged(profile, vehicle))
                .collect()
        })
        .unwrap_or_default()
}

pub fn damage_time(profile: &BlkBlock, vehicle: &str) -> Option<i64> {
    match vehicle_field(profile, vehicle, "time") {
        Some(BlkValue::Int64(value)) => Some(*value),
        _ => None,
    }
}

pub fn set_vehicle_damage(
    profile: &mut BlkBlock,
    vehicle: &str,
    hp: f64,
    last_game_mode: i32,
    time: i64,
) {
    if let Some(entry) =
        find_block_mut(profile, HANGAR).and_then(|hangar| find_block_mut(hangar, vehicle))
    {
        set_param(entry, "hp", BlkValue::Real(hp as f32));
        set_int64(entry, "time", time);
        set_int(entry, "lastGameMode", last_game_mode);
    }
}

pub fn clear_vehicle_damage(profile: &mut BlkBlock, vehicle: &str) {
    if let Some(entry) =
        find_block_mut(profile, HANGAR).and_then(|hangar| find_block_mut(hangar, vehicle))
    {
        entry
            .params
            .retain(|param| param.name != "hp" && param.name != "time");
    }
}

/// Uses one free repair on an owned vehicle if it still has an allowance.
pub fn consume_free_repair(profile: &mut BlkBlock, vehicle: &str, allowance: i64) -> bool {
    let Some(entry) =
        find_block_mut(profile, HANGAR).and_then(|hangar| find_block_mut(hangar, vehicle))
    else {
        return false;
    };
    let used = int_field(entry, FREE_REPAIRS).unwrap_or(0).max(0);
    if used >= allowance {
        return false;
    }
    set_int64(entry, FREE_REPAIRS, used + 1);
    true
}

pub fn set_bool_field_on(block: &mut BlkBlock, name: &str, value: bool) {
    set_bool(block, name, value);
}

// ---------------------------------------------------------------------------------------
// Classic item records (`items/<uid>`)
// ---------------------------------------------------------------------------------------

const ITEMS_BLOCK: &str = "items";
const ADDED_COUNT: &str = "numTotalAddedItems";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedItem {
    pub uid: String,
    pub id: String,
    pub item_type: String,
    pub count: i64,
    pub expires_at: Option<i64>,
}

pub struct NewItem {
    pub id: String,
    pub item_type: String,
    pub count: i64,
    pub expires_at: Option<i64>,
    pub params: Vec<BlkParam>,
    pub blocks: Vec<BlkBlock>,
}

pub fn owned_items(profile: &BlkBlock) -> Vec<OwnedItem> {
    find_block(profile, ITEMS_BLOCK)
        .map(|items| items.blocks.iter().filter_map(item_of_record).collect())
        .unwrap_or_default()
}

pub fn owned_item(profile: &BlkBlock, uid: &str) -> Option<OwnedItem> {
    item_record(profile, uid).and_then(item_of_record)
}

fn item_of_record(record: &BlkBlock) -> Option<OwnedItem> {
    let id = string_field(record, "id")?;
    let item_type = string_field(record, "type")?;
    let expires_at = match find_param(record, "expiredTimeH").map(|param| &param.value) {
        Some(BlkValue::Int64(value)) if *value >= 0 => Some(*value),
        _ => None,
    };
    Some(OwnedItem {
        uid: record.name.to_string_lossy().into_owned(),
        id: id.to_string(),
        item_type: item_type.to_string(),
        count: int_field(record, "instCount").unwrap_or(0),
        expires_at,
    })
}

/// Add an item under a new uid (`item_<time hex>_<count hex>`); returns the uid.
pub fn add_item(profile: &mut BlkBlock, item: NewItem, now: i64) -> String {
    let items = ensure_block(profile, ITEMS_BLOCK);
    let added = int_field(items, ADDED_COUNT).unwrap_or(0) + 1;
    set_int(items, ADDED_COUNT, added as i32);
    let uid = format!("item_{now:016x}_{added:x}");
    let mut params = vec![
        BlkParam::new("id", BlkValue::String(item.id.into())),
        BlkParam::new("type", BlkValue::String(item.item_type.into())),
    ];
    if let Some(expires_at) = item.expires_at {
        params.push(BlkParam::new("expiredTimeH", BlkValue::Int64(expires_at)));
    }
    params.push(BlkParam::new("instCount", BlkValue::Int64(item.count)));
    params.extend(item.params);
    let mut record = BlkBlock::new(uid.as_str());
    record.params = params;
    record.blocks = item.blocks;
    items.blocks.push(record);
    uid
}

pub fn set_item_count(profile: &mut BlkBlock, uid: &str, count: i64) {
    if let Some(record) = item_record_mut(profile, uid) {
        set_int64(record, "instCount", count);
    }
}

pub fn set_item_expiry(profile: &mut BlkBlock, uid: &str, expires_at: i64) {
    if let Some(record) = item_record_mut(profile, uid) {
        set_int64(record, "expiredTimeH", expires_at);
    }
}

// ---------------------------------------------------------------------------------------
// Bought decorations (`resourcesInfo/core`)
// ---------------------------------------------------------------------------------------

const RESOURCES: &str = "resourcesInfo";
const RESOURCES_CORE: &str = "core";

pub fn owns_resource(profile: &BlkBlock, key: &str) -> bool {
    find_block(profile, RESOURCES)
        .and_then(|resources| find_block(resources, RESOURCES_CORE))
        .and_then(|core| find_block(core, key))
        .is_some()
}

pub fn add_resource(profile: &mut BlkBlock, key: &str, spent: Price) {
    let entry = ensure_block(
        ensure_block(ensure_block(profile, RESOURCES), RESOURCES_CORE),
        key,
    );
    if spent.silver_lions != 0 {
        set_int(entry, "spendWP", spent.silver_lions as i32);
    }
    if spent.golden_eagles != 0 {
        set_int(entry, "spendGold", spent.golden_eagles as i32);
    }
}

// ---------------------------------------------------------------------------------------
// Decal and attachable layouts (`decals`, `attachables`)
// ---------------------------------------------------------------------------------------

/// The layouts of one kind as the client keeps them (a root holding the vehicle blocks).
pub fn decor_layouts(profile: &BlkBlock, kind: &str) -> BlkBlock {
    let blocks = find_block(profile, kind)
        .map(|block| block.blocks.clone())
        .unwrap_or_default();
    let mut root = BlkBlock::new("");
    root.blocks = blocks;
    root
}

/// Replace the given skins' layouts: `changes = { <vehicle>{ <skin>{ ... } } }`.
pub fn save_decor_layouts(profile: &mut BlkBlock, kind: &str, changes: &BlkBlock) {
    let layouts = ensure_block(profile, kind);
    for vehicle in &changes.blocks {
        let saved = ensure_block(layouts, &vehicle.name.to_string_lossy());
        for skin in &vehicle.blocks {
            match saved
                .blocks
                .iter()
                .position(|entry| entry.name == skin.name)
            {
                Some(index) => saved.blocks[index] = skin.clone(),
                None => saved.blocks.push(skin.clone()),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Custom weapon presets (`weaponPresets/<vehicle>/<preset>`)
// ---------------------------------------------------------------------------------------

const WEAPON_PRESETS: &str = "weaponPresets";

pub fn vehicle_weapon_presets(profile: &BlkBlock, vehicle: &str) -> Vec<BlkBlock> {
    find_block(profile, WEAPON_PRESETS)
        .and_then(|root| find_block(root, vehicle))
        .map(|block| block.blocks.clone())
        .unwrap_or_default()
}

pub fn upsert_vehicle_weapon_preset(profile: &mut BlkBlock, vehicle: &str, preset: &BlkBlock) {
    let root = ensure_block(profile, WEAPON_PRESETS);
    let unit = ensure_block(root, vehicle);
    match unit
        .blocks
        .iter()
        .position(|entry| entry.name == preset.name)
    {
        Some(index) => unit.blocks[index] = preset.clone(),
        None => unit.blocks.push(preset.clone()),
    }
}

pub fn delete_vehicle_weapon_preset(profile: &mut BlkBlock, vehicle: &str, preset_name: &str) {
    let root = ensure_block(profile, WEAPON_PRESETS);
    let index = root.blocks.iter().position(|entry| entry.name == vehicle);
    if let Some(index) = index {
        let unit = &mut root.blocks[index];
        unit.blocks.retain(|entry| entry.name != preset_name);
        if unit.blocks.is_empty() && unit.params.is_empty() {
            root.blocks.remove(index);
        }
    }
}

pub fn clear_vehicle_weapon_presets(profile: &mut BlkBlock, vehicle: &str) {
    let root = ensure_block(profile, WEAPON_PRESETS);
    root.blocks.retain(|entry| entry.name != vehicle);
}

// ---------------------------------------------------------------------------------------
// Money additions and premium entitlement
// ---------------------------------------------------------------------------------------

pub fn add_silver_lions(profile: &mut BlkBlock, amount: i64) {
    if amount > 0 {
        let earned = int_field(profile, "warpointsPos").unwrap_or(0);
        set_int64(profile, "warpointsPos", earned.saturating_add(amount));
    }
}

pub fn add_golden_eagles(profile: &mut BlkBlock, amount: i64) {
    if amount > 0 {
        let gold = int_field(profile, "goldBalance").unwrap_or(0);
        let next = gold.saturating_add(amount).min(GOLD_MAX);
        set_int(profile, "goldBalance", next as i32);
    }
}

const TICKS_PER_DAY: i64 = 86_400 * 10_000_000;

/// Remaining whole days (rounded up) of Premium Account, or 0 when inactive.
pub fn remaining_premium_days(profile: &BlkBlock, now_filetime: i64) -> i64 {
    let Some(entry) =
        find_block(profile, "entitlementsInfo").and_then(|info| find_block(info, "PremiumAccount"))
    else {
        return 0;
    };
    if int_field(entry, "count").unwrap_or(0) <= 0 {
        return 0;
    }
    let expires = int_field(entry, "expiredTime").unwrap_or(0);
    if expires <= now_filetime {
        return 0;
    }
    (expires - now_filetime + TICKS_PER_DAY - 1) / TICKS_PER_DAY
}

pub fn is_auto_refill_weapons_enabled(profile: &BlkBlock) -> bool {
    bool_field(profile, "autoRefillWeapons").unwrap_or(true)
}

pub fn is_auto_repair_enabled(profile: &BlkBlock) -> bool {
    bool_field(profile, "autoRepairAircrafts").unwrap_or(true)
}

// ---------------------------------------------------------------------------------------
// Crews: slotted vehicles and lookup by country/vehicle
// ---------------------------------------------------------------------------------------

fn is_crew_block_name(name: Option<&str>) -> bool {
    name.and_then(|name| name.strip_prefix('c'))
        .is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
}

pub fn all_crews(profile: &BlkBlock) -> Vec<&BlkBlock> {
    find_block(profile, "crews")
        .map(|crews| {
            crews
                .blocks
                .iter()
                .filter(|crew| is_crew_block_name(crew.name.as_str()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn crew_mut(profile: &mut BlkBlock, crew_id: i32) -> Option<&mut BlkBlock> {
    let name = format!("c{crew_id}");
    find_block_mut(profile, "crews")
        .and_then(|crews| crews.blocks.iter_mut().find(|crew| crew.name == name))
}

pub fn crew_id_of(crew: &BlkBlock) -> Option<i32> {
    crew.name
        .as_str()
        .and_then(|name| name.strip_prefix('c'))
        .and_then(|digits| digits.parse::<i32>().ok())
}

fn crew_current_vehicle(crew: &BlkBlock) -> Option<&str> {
    find_block(crew, AIRCRAFTS)
        .and_then(|aircrafts| find_param(aircrafts, CURRENT))
        .and_then(|param| match &param.value {
            BlkValue::String(value) => value.as_str().filter(|text| !text.is_empty()),
            _ => None,
        })
}

pub fn crew_vehicles_of_country(profile: &BlkBlock, country: &str) -> Vec<String> {
    all_crews(profile)
        .into_iter()
        .filter(|crew| crew_country(crew) == Some(country))
        .filter_map(|crew| crew_current_vehicle(crew).map(str::to_string))
        .collect()
}

pub fn crew_slot_vehicle_of_country(
    profile: &BlkBlock,
    country: &str,
    slot_index: usize,
) -> Option<String> {
    all_crews(profile)
        .into_iter()
        .filter(|crew| crew_country(crew) == Some(country))
        .nth(slot_index)
        .and_then(crew_current_vehicle)
        .map(str::to_string)
}

pub fn crew_for_vehicle_in_country<'a>(
    profile: &'a BlkBlock,
    country: &str,
    vehicle: &str,
) -> Option<&'a BlkBlock> {
    let crews: Vec<&BlkBlock> = all_crews(profile)
        .into_iter()
        .filter(|crew| crew_country(crew) == Some(country))
        .collect();
    if let Some(slotted) = crews
        .iter()
        .copied()
        .find(|crew| crew_current_vehicle(crew) == Some(vehicle))
    {
        return Some(slotted);
    }
    crews.into_iter().find(|crew| {
        find_block(crew, AIRCRAFTS).is_some_and(|aircrafts| {
            aircrafts.params.iter().any(|param| {
                param.name == TRAINED
                    && matches!(&param.value, BlkValue::String(value) if value.as_str() == Some(vehicle))
            })
        })
    })
}

pub fn crew_id_for_vehicle_in_country(
    profile: &BlkBlock,
    country: &str,
    vehicle: &str,
) -> Option<i32> {
    crew_for_vehicle_in_country(profile, country, vehicle).and_then(crew_id_of)
}

// ---------------------------------------------------------------------------------------
// User logs (EULT_* entries)
// ---------------------------------------------------------------------------------------

pub const EULT_SESSION_RESULT: i64 = 2;
pub const EULT_BUYENTITLEMENT: i64 = 13;
pub const EULT_NEW_STREAK: i64 = 18;
pub const EULT_OPEN_TROPHY: i64 = 30;
pub const EULT_BUY_TROPHY: i64 = 20;
pub const EULT_CHARD_AWARD: i64 = 25;
pub const EULT_REMOVE_ITEM: i64 = 37;

pub struct NewUserLogEntry {
    pub entry_type: i64,
    pub time_sec: i64,
    pub room_id: i64,
    pub body_params: Vec<BlkParam>,
    pub body_blocks: Vec<BlkBlock>,
}

fn hex_log_id(name: &str) -> Option<u64> {
    if name.len() != 16 || !name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(name, 16).ok()
}

pub fn append_user_log(profile: &mut BlkBlock, entry: NewUserLogEntry) -> String {
    let logs = ensure_block(profile, "userlogs");
    let time_id = entry.time_sec.saturating_mul(1000).max(0) as u64;
    let mut highest_id = 0u64;
    for log in &logs.blocks {
        if let Some(log_id) = log.name.as_str().and_then(hex_log_id) {
            if log_id > highest_id {
                highest_id = log_id;
            }
        }
    }
    let id = if time_id > highest_id {
        time_id
    } else {
        highest_id + 1
    };
    let id_hex = format!("{id:016x}");
    let params = vec![
        BlkParam::new("type", BlkValue::Int(entry.entry_type as i32)),
        BlkParam::new("time", BlkValue::Int(entry.time_sec as i32)),
        BlkParam::new("roomId", BlkValue::Int64(entry.room_id)),
    ];
    let body = BlkBlock {
        name: "body".into(),
        params: entry.body_params,
        blocks: entry.body_blocks,
    };
    logs.blocks.push(BlkBlock {
        name: id_hex.as_str().into(),
        params,
        blocks: vec![body],
    });
    id_hex
}

fn is_pending_purchase_receipt(log: &BlkBlock) -> bool {
    if int_field(log, "type") != Some(EULT_BUYENTITLEMENT) {
        return false;
    }
    if bool_field(log, "disabled") == Some(true) {
        return false;
    }
    find_block(log, "body").is_some_and(|body| find_block(body, "purchaseReceipt").is_some())
}

/// Keep the newest `keep` user logs and any purchase receipts the client has not seen.
pub fn trim_user_logs(profile: &mut BlkBlock, keep: usize) {
    let Some(logs) = find_block_mut(profile, "userlogs") else {
        return;
    };
    if logs.blocks.len() <= keep {
        return;
    }
    let cutoff = logs.blocks.len() - keep;
    let mut index = 0usize;
    logs.blocks.retain(|log| {
        let current = index;
        index += 1;
        current >= cutoff || is_pending_purchase_receipt(log)
    });
}

pub fn disable_user_logs(profile: &mut BlkBlock, ids: &[String]) {
    let Some(logs) = find_block_mut(profile, "userlogs") else {
        return;
    };
    for entry in &mut logs.blocks {
        if entry
            .name
            .as_str()
            .is_some_and(|name| ids.iter().any(|id| id == name))
        {
            set_bool(entry, "disabled", true);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Vehicle research bonus battles used today (`wtoResearchBonus`)
// ---------------------------------------------------------------------------------------

const RESEARCH_BONUS: &str = "wtoResearchBonus";

pub fn research_bonus_battles_used(
    profile: &BlkBlock,
    country: &str,
    vehicle_type: &str,
    now_unix_sec: i64,
) -> i64 {
    let day = now_unix_sec.div_euclid(86_400);
    let Some(block) = find_block(profile, RESEARCH_BONUS) else {
        return 0;
    };
    if int_field(block, "day") != Some(day) {
        return 0;
    }
    find_block(block, country)
        .and_then(|country_block| int_field(country_block, vehicle_type))
        .unwrap_or(0)
}

pub fn use_research_bonus_battle(
    profile: &mut BlkBlock,
    country: &str,
    vehicle_type: &str,
    now_unix_sec: i64,
) {
    let used = research_bonus_battles_used(profile, country, vehicle_type, now_unix_sec);
    let day = now_unix_sec.div_euclid(86_400);
    let block = ensure_block(profile, RESEARCH_BONUS);
    if int_field(block, "day") != Some(day) {
        block.blocks.clear();
        set_int(block, "day", day as i32);
    }
    let country_block = ensure_block(block, country);
    set_int(country_block, vehicle_type, (used + 1) as i32);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{add_crew, put_vehicle_in_crew};

    fn log_entry(entry_type: i64, time_sec: i64) -> NewUserLogEntry {
        NewUserLogEntry {
            entry_type,
            time_sec,
            room_id: 0,
            body_params: Vec::new(),
            body_blocks: Vec::new(),
        }
    }

    #[test]
    fn user_log_ids_increase_and_trim_keeps_an_unread_purchase_receipt() {
        let mut profile = BlkBlock::new("");
        let mut receipt = log_entry(EULT_BUYENTITLEMENT, 100);
        receipt.body_blocks.push(BlkBlock::new("purchaseReceipt"));
        append_user_log(&mut profile, receipt);
        let first = append_user_log(&mut profile, log_entry(EULT_SESSION_RESULT, 101));
        let second = append_user_log(&mut profile, log_entry(EULT_SESSION_RESULT, 102));
        assert!(second > first);
        append_user_log(&mut profile, log_entry(EULT_SESSION_RESULT, 103));
        let logs = find_block(&profile, "userlogs").unwrap();
        assert_eq!(logs.blocks.len(), 4);
        trim_user_logs(&mut profile, 2);
        let logs = find_block(&profile, "userlogs").unwrap();
        // The newest two logs plus the older unread purchase receipt are kept.
        assert_eq!(logs.blocks.len(), 3);
        assert!(logs
            .blocks
            .iter()
            .any(|log| int_field(log, "type") == Some(EULT_BUYENTITLEMENT)));
    }

    #[test]
    fn crew_helpers_read_slots_and_find_a_crew_by_vehicle() {
        let mut profile = BlkBlock::new("");
        let first = add_crew(&mut profile, "country_usa");
        let second = add_crew(&mut profile, "country_usa");
        let third = add_crew(&mut profile, "country_germany");
        assert_eq!(first, 0);
        assert_eq!(second, 1);
        assert_eq!(third, 2);
        for (id, vehicle) in [(first, "v1"), (second, ""), (third, "v2")] {
            let crew = crew_mut(&mut profile, id).unwrap();
            if vehicle.is_empty() {
                continue;
            }
            put_vehicle_in_crew(crew, vehicle);
        }
        assert_eq!(
            crew_vehicles_of_country(&profile, "country_usa"),
            vec!["v1".to_string()]
        );
        assert_eq!(
            crew_slot_vehicle_of_country(&profile, "country_usa", 0),
            Some("v1".to_string())
        );
        assert_eq!(
            crew_slot_vehicle_of_country(&profile, "country_usa", 1),
            None
        );
        assert_eq!(
            crew_id_for_vehicle_in_country(&profile, "country_usa", "v1"),
            Some(first)
        );
        assert_eq!(
            crew_id_for_vehicle_in_country(&profile, "country_usa", "v2"),
            None
        );
    }
}
