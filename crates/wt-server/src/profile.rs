//! The player's profile: the BLK document the client loads after sign-in, and the rules that
//! give a new account its starting content.
//!
//! Ported from WT-Offline `apps/server/src/profile` (AGPL-3.0-or-later).

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use wt_blk::{ensure_block, find_block, find_block_mut, find_param, set_param, BlkBlock, BlkValue};

use crate::error::Result;
use crate::game::{GameFiles, CHAR_PACK, SHOP, VEHICLE_ECONOMY};

/// Gaijin counts time in FILETIME ticks: 100 ns since 1601-01-01.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MILLISECOND: i64 = 10_000;

const HANGAR: &str = "hangar";
const ERAS: &str = "eras";
const PVE_PROGRESS: &str = "pveProgress";
const MISSIONS: &str = "missions";
const STORE_CART: &str = "wtoStoreCart";
const APPEARANCE: &str = "pilotAppearance";
const DEFAULT_PILOT_ICON: &str = "cardicon_default";

const EARNED: &str = "warpointsPos";
const SPENT: &str = "warpointsNeg";
const GOLD: &str = "goldBalance";
const GJN: &str = "gjnBalanceCents";

const CREWS: &str = "crews";
const AIRCRAFTS: &str = "aircrafts";
const TRAINED: &str = "trained";
const CURRENT: &str = "current";
const UNLOCKS: &str = "unlocks";
const UNLOCK: &str = "unlock";
const ITEM: &str = "item";

/// The tutorials that gate a difficulty count as completed on every difficulty.
const DIFFICULTY_GATING_TUTORIAL: &str = "tutorial/tutorialB_takeoff_and_landing";
const HIGHEST_DIFFICULTY: i32 = 2;
const FIRST_RANK: i32 = 1;

/// Money a new account starts with (the upstream `tuning/new-profile.jsonc` values).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartingBalance {
    pub silver_lions: i64,
    pub golden_eagles: i32,
    pub gjn_cents: i64,
}

impl Default for StartingBalance {
    fn default() -> Self {
        Self {
            silver_lions: 150_000,
            golden_eagles: 500,
            gjn_cents: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveVehicle {
    pub name: String,
    pub country: String,
}

/// Everything a new account starts with besides Gaijin's template.
pub struct StartingContent {
    pub reserve_vehicles: Vec<ReserveVehicle>,
    /// Country -> tech-tree branch names, in `config/shop.blk` order.
    pub branches: Vec<(String, Vec<String>)>,
    pub balance: StartingBalance,
}

impl StartingContent {
    /// Read the reserve vehicles and tech-tree branches out of the player's char pack.
    pub fn load(game: &GameFiles) -> Result<Self> {
        let pack = game.pack(CHAR_PACK)?;
        let economy = pack.read_blk(VEHICLE_ECONOMY)?;
        let shop = pack.read_blk(SHOP)?;

        let economy: HashMap<&wt_blk::BlkText, &BlkBlock> = economy
            .blocks
            .iter()
            .map(|vehicle| (&vehicle.name, vehicle))
            .collect();

        let mut reserve_vehicles: Vec<ReserveVehicle> = Vec::new();
        let mut seen: Vec<wt_blk::BlkText> = Vec::new();
        let mut branches: Vec<(String, Vec<String>)> = Vec::new();
        for country in &shop.blocks {
            branches.push((
                country.name.to_string_lossy().into_owned(),
                country
                    .blocks
                    .iter()
                    .map(|branch| branch.name.to_string_lossy().into_owned())
                    .collect(),
            ));
            let mut names = Vec::new();
            for branch in &country.blocks {
                collect_names(branch, &mut names);
            }
            for name in names {
                let Some(vehicle) = economy.get(&name) else {
                    continue;
                };
                if seen.contains(&name) || !is_reserve_vehicle(vehicle) {
                    continue;
                }
                seen.push(name.clone());
                reserve_vehicles.push(ReserveVehicle {
                    name: name.to_string_lossy().into_owned(),
                    country: country.name.to_string_lossy().into_owned(),
                });
            }
        }

        Ok(Self {
            reserve_vehicles,
            branches,
            balance: StartingBalance::default(),
        })
    }
}

/// A vehicle is free to every player when none of its repair costs is above zero.
fn is_reserve_vehicle(vehicle: &BlkBlock) -> bool {
    [
        "repairCostArcade",
        "repairCostHistorical",
        "repairCostSimulation",
    ]
    .iter()
    .all(|name| real_field(vehicle, name).unwrap_or(0.0) <= 0.0)
}

/// Every block name below a block, depth first.
fn collect_names(block: &BlkBlock, names: &mut Vec<wt_blk::BlkText>) {
    for child in &block.blocks {
        names.push(child.name.clone());
        collect_names(child, names);
    }
}

/// The vehicle type the client names in the profile's `eras` parameters.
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

pub fn int_field(block: &BlkBlock, name: &str) -> Option<i64> {
    match &find_param(block, name)?.value {
        BlkValue::Int(value) => Some(i64::from(*value)),
        BlkValue::Int64(value) => Some(*value),
        _ => None,
    }
}

pub fn real_field(block: &BlkBlock, name: &str) -> Option<f64> {
    match &find_param(block, name)?.value {
        BlkValue::Int(value) => Some(f64::from(*value)),
        BlkValue::Int64(value) => Some(*value as f64),
        BlkValue::Real(value) => Some(f64::from(*value)),
        _ => None,
    }
}

pub fn string_field<'a>(block: &'a BlkBlock, name: &str) -> Option<&'a str> {
    match &find_param(block, name)?.value {
        BlkValue::String(value) => value.as_str(),
        _ => None,
    }
}

pub fn bool_field(block: &BlkBlock, name: &str) -> Option<bool> {
    match &find_param(block, name)?.value {
        BlkValue::Bool(value) => Some(*value),
        _ => None,
    }
}

pub fn set_int(block: &mut BlkBlock, name: &str, value: i32) {
    set_param(block, name, BlkValue::Int(value));
}

pub fn set_int64(block: &mut BlkBlock, name: &str, value: i64) {
    set_param(block, name, BlkValue::Int64(value));
}

pub fn set_string(block: &mut BlkBlock, name: &str, value: &str) {
    set_param(block, name, BlkValue::String(value.into()));
}

pub fn set_bool(block: &mut BlkBlock, name: &str, value: bool) {
    set_param(block, name, BlkValue::Bool(value));
}

/// A new account's profile: Gaijin's template plus the starting content and balances.
pub fn new_profile(template: &BlkBlock, content: &StartingContent) -> BlkBlock {
    let mut profile = template.clone();
    apply_starting_content(&mut profile, content);
    set_silver_lions(&mut profile, content.balance.silver_lions);
    set_golden_eagles(&mut profile, content.balance.golden_eagles);
    set_gjn_cents(&mut profile, content.balance.gjn_cents);
    profile
}

/// Bring a profile up to date; applying it again changes nothing. This also upgrades older
/// saves, which may predate the starting content.
pub fn apply_starting_content(profile: &mut BlkBlock, content: &StartingContent) {
    for vehicle in &content.reserve_vehicles {
        add_owned_vehicle(profile, &vehicle.name);
    }
    for (country, branches) in &content.branches {
        for branch in branches {
            if let Some(vehicle_type) = vehicle_type_of_branch(branch) {
                open_ranks_up_to(profile, country, vehicle_type, FIRST_RANK);
            }
        }
    }
    record_mission_completed(profile, DIFFICULTY_GATING_TUTORIAL, HIGHEST_DIFFICULTY);
}

/// The profile as the char service hands it to the client.
///
/// `charDrivenNick` is where the client reads the player's name from; `serverTime` is the
/// char server's clock (without it every expiry and time limit is wrong).
pub fn client_profile(saved: &BlkBlock, nick: &str) -> BlkBlock {
    let mut profile = saved.clone();
    profile.blocks.retain(|block| block.name != STORE_CART);
    let pilot_icon = find_block(&profile, APPEARANCE)
        .and_then(|appearance| string_field(appearance, "pilotIcon"))
        .filter(|icon| !icon.is_empty())
        .map(str::to_string)
        .or_else(|| {
            string_field(&profile, "pilotIcon")
                .filter(|icon| !icon.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| DEFAULT_PILOT_ICON.to_string());
    set_string(&mut profile, "pilotIcon", &pilot_icon);
    set_string(&mut profile, "charDrivenNick", nick);
    set_int64(&mut profile, "serverTime", server_time_now());
    profile
}

pub fn server_time_now() -> i64 {
    server_time_from_unix_ms(unix_ms_now())
}

/// Milliseconds since the Unix epoch.
pub fn unix_ms_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Unix milliseconds to FILETIME ticks.
pub fn server_time_from_unix_ms(milliseconds: i64) -> i64 {
    milliseconds
        .saturating_mul(TICKS_PER_MILLISECOND)
        .saturating_add(UNIX_EPOCH_TICKS)
}

pub fn server_time_to_unix_seconds(time: i64) -> i64 {
    (time - UNIX_EPOCH_TICKS) / (1000 * TICKS_PER_MILLISECOND)
}

/// A whole or fractional number of hours as ticks.
pub fn hours_to_ticks(hours: f64) -> i64 {
    (hours * 3_600_000.0).round() as i64 * TICKS_PER_MILLISECOND
}

pub const TICKS_PER_HOUR: i64 = 3_600_000 * TICKS_PER_MILLISECOND;

pub fn add_owned_vehicle(profile: &mut BlkBlock, vehicle: &str) {
    let hangar = ensure_block(profile, HANGAR);
    if !hangar.blocks.iter().any(|owned| owned.name == vehicle) {
        hangar.blocks.push(BlkBlock::new(vehicle));
    }
}

pub fn owns_vehicle(profile: &BlkBlock, vehicle: &str) -> bool {
    find_block(profile, HANGAR).is_some_and(|hangar| {
        hangar
            .blocks
            .iter()
            .any(|owned| owned.name.as_str() == Some(vehicle))
    })
}

pub fn open_rank(profile: &BlkBlock, country: &str, vehicle_type: &str) -> i32 {
    find_block(profile, ERAS)
        .and_then(|eras| int_field(eras, &format!("{vehicle_type}_{country}")))
        .unwrap_or(0) as i32
}

/// Open ranks up to this one; a higher rank already open stays open.
pub fn open_ranks_up_to(profile: &mut BlkBlock, country: &str, vehicle_type: &str, rank: i32) {
    if open_rank(profile, country, vehicle_type) >= rank {
        return;
    }
    let eras = ensure_block(profile, ERAS);
    set_int(eras, &format!("{vehicle_type}_{country}"), rank);
}

pub fn record_mission_completed(profile: &mut BlkBlock, mission: &str, highest: i32) {
    let missions = ensure_block(ensure_block(profile, PVE_PROGRESS), MISSIONS);
    let entry = ensure_block(missions, mission);
    for difficulty in 0..=highest {
        set_bool(entry, &format!("diff_{difficulty}"), true);
    }
}

pub fn silver_lions(profile: &BlkBlock) -> i64 {
    int_field(profile, EARNED).unwrap_or(0) - int_field(profile, SPENT).unwrap_or(0)
}

pub fn set_silver_lions(profile: &mut BlkBlock, amount: i64) {
    let spent = int_field(profile, SPENT).unwrap_or(0);
    set_int64(profile, EARNED, amount.saturating_add(spent));
}

pub fn set_golden_eagles(profile: &mut BlkBlock, amount: i32) {
    set_int(profile, GOLD, amount);
}

pub fn golden_eagles(profile: &BlkBlock) -> i32 {
    int_field(profile, GOLD)
        .unwrap_or(0)
        .clamp(0, i32::MAX as i64) as i32
}

pub fn set_gjn_cents(profile: &mut BlkBlock, amount: i64) {
    set_int64(profile, GJN, amount);
}

/// Owned vehicles, in profile order.
pub fn owned_vehicles(profile: &BlkBlock) -> Vec<String> {
    find_block(profile, HANGAR)
        .map(|hangar| {
            hangar
                .blocks
                .iter()
                .filter_map(|owned| owned.name.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Record the unlock as earned, rewriting an existing entry for it.
pub fn add_unlock(profile: &mut BlkBlock, name: &str) {
    let unlocks = ensure_block(profile, UNLOCKS);
    if let Some(existing) = unlocks
        .blocks
        .iter_mut()
        .find(|unlock| unlock.name == UNLOCK && string_field(unlock, ITEM) == Some(name))
    {
        existing.params = earned_unlock_params(name);
        return;
    }
    let mut unlock = BlkBlock::new(UNLOCK);
    unlock.params = earned_unlock_params(name);
    unlocks.blocks.push(unlock);
}

fn earned_unlock_params(name: &str) -> Vec<wt_blk::BlkParam> {
    vec![
        wt_blk::BlkParam::new(ITEM, BlkValue::String(name.into())),
        wt_blk::BlkParam::new("cachedIndex", BlkValue::Int(-1)),
        wt_blk::BlkParam::new("expired", BlkValue::Bool(false)),
        wt_blk::BlkParam::new("earned", BlkValue::Bool(true)),
    ]
}

pub fn earned_unlocks(profile: &BlkBlock) -> Vec<String> {
    find_block(profile, UNLOCKS)
        .map(|unlocks| {
            unlocks
                .blocks
                .iter()
                .filter(|unlock| {
                    unlock.name == UNLOCK && bool_field(unlock, "earned") == Some(true)
                })
                .filter_map(|unlock| string_field(unlock, ITEM).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// A crew slot -> vehicle assignment from `cln_set_starting_info` / `cln_bulk_train_aircraft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewSlotAssignment {
    pub crew_id: i32,
    /// Empty: the slot stays empty.
    pub vehicle: String,
}

pub fn crew_of(profile: &BlkBlock, crew_id: i32) -> Option<&BlkBlock> {
    let name = format!("c{crew_id}");
    find_block(profile, CREWS)?
        .blocks
        .iter()
        .find(|crew| crew.name == name)
}

pub fn crew_country(crew: &BlkBlock) -> Option<&str> {
    string_field(crew, "country")
}

pub fn crew_count_of(profile: &BlkBlock, country: &str) -> usize {
    find_block(profile, CREWS)
        .map(|crews| {
            crews
                .blocks
                .iter()
                .filter(|crew| crew_country(crew) == Some(country))
                .count()
        })
        .unwrap_or(0)
}

/// Add an empty crew for the country, numbered after every existing crew; returns its id.
pub fn add_crew(profile: &mut BlkBlock, country: &str) -> i32 {
    let crews = ensure_block(profile, CREWS);
    let mut next = 0;
    for crew in &crews.blocks {
        let Some(name) = crew.name.as_str() else {
            continue;
        };
        let Some(digits) = name.strip_prefix('c') else {
            continue;
        };
        if digits.bytes().all(|byte| byte.is_ascii_digit()) {
            if let Ok(id) = digits.parse::<i32>() {
                next = next.max(id + 1);
            }
        }
    }
    let mut crew = BlkBlock::new(format!("c{next}"));
    crew.params.push(wt_blk::BlkParam::new(
        "country",
        BlkValue::String(country.into()),
    ));
    crew.blocks.push(BlkBlock::new(AIRCRAFTS));
    crews.blocks.push(crew);
    next
}

/// Every crew exists and every vehicle is owned.
pub fn can_assign_crew_slots(profile: &BlkBlock, assignments: &[CrewSlotAssignment]) -> bool {
    assignments.iter().all(|assignment| {
        crew_of(profile, assignment.crew_id).is_some()
            && (assignment.vehicle.is_empty() || owns_vehicle(profile, &assignment.vehicle))
    })
}

pub fn assign_crew_slots(profile: &mut BlkBlock, assignments: &[CrewSlotAssignment]) {
    for assignment in assignments {
        let crew_id = assignment.crew_id;
        let Some(crew) = find_block_mut(profile, CREWS).and_then(|crews| {
            let name = format!("c{crew_id}");
            crews.blocks.iter_mut().find(|crew| crew.name == name)
        }) else {
            continue;
        };
        if assignment.vehicle.is_empty() {
            empty_crew_slot(crew);
        } else {
            put_vehicle_in_crew(crew, &assignment.vehicle);
        }
    }
}

fn empty_crew_slot(crew: &mut BlkBlock) {
    if let Some(vehicles) = find_block_mut(crew, AIRCRAFTS) {
        vehicles.params.retain(|param| param.name != CURRENT);
    }
}

/// Train the crew for the vehicle without changing its slot. `current` stays last.
pub fn train_crew_for(crew: &mut BlkBlock, vehicle: &str) {
    let vehicles = ensure_block(crew, AIRCRAFTS);
    let already = vehicles.params.iter().any(|param| {
        param.name == TRAINED
            && matches!(&param.value, BlkValue::String(value) if value.as_str() == Some(vehicle))
    });
    if already {
        return;
    }
    let current: Vec<wt_blk::BlkParam> = vehicles
        .params
        .iter()
        .filter(|param| param.name == CURRENT)
        .cloned()
        .collect();
    vehicles.params.retain(|param| param.name != CURRENT);
    vehicles.params.push(wt_blk::BlkParam::new(
        TRAINED,
        BlkValue::String(vehicle.into()),
    ));
    vehicles.params.extend(current);
}

/// Train the crew for the vehicle, leaving the vehicle in its slot as it is.
pub fn train_crew_keeping_slot(profile: &mut BlkBlock, assignment: &CrewSlotAssignment) {
    if assignment.vehicle.is_empty() {
        return;
    }
    let name = format!("c{}", assignment.crew_id);
    if let Some(crews) = find_block_mut(profile, CREWS) {
        if let Some(crew) = crews.blocks.iter_mut().find(|crew| crew.name == name) {
            train_crew_for(crew, &assignment.vehicle);
        }
    }
}

/// Train the crew for the vehicle (once) and put it in the crew's slot.
pub fn put_vehicle_in_crew(crew: &mut BlkBlock, vehicle: &str) {
    empty_crew_slot(crew);
    let vehicles = ensure_block(crew, AIRCRAFTS);
    if !vehicles.params.iter().any(|param| {
        param.name == TRAINED
            && matches!(&param.value, BlkValue::String(value) if value.as_str() == Some(vehicle))
    }) {
        vehicles.params.push(wt_blk::BlkParam::new(
            TRAINED,
            BlkValue::String(vehicle.into()),
        ));
    }
    vehicles.params.push(wt_blk::BlkParam::new(
        CURRENT,
        BlkValue::String(vehicle.into()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::{decode_blk, encode_blk, LABEL_SELF_CONTAINED};

    fn template() -> BlkBlock {
        let mut root = BlkBlock::new("");
        root.blocks.push(BlkBlock::new("hangar"));
        root.blocks.push(BlkBlock::new("crews"));
        root
    }

    fn content() -> StartingContent {
        StartingContent {
            reserve_vehicles: vec![ReserveVehicle {
                name: "bf2c_1".to_string(),
                country: "country_usa".to_string(),
            }],
            branches: vec![(
                "country_usa".to_string(),
                vec!["aviation".to_string(), "army".to_string()],
            )],
            balance: StartingBalance::default(),
        }
    }

    #[test]
    fn a_new_profile_gets_the_starting_content_and_money() {
        let profile = new_profile(&template(), &content());
        assert!(owns_vehicle(&profile, "bf2c_1"));
        assert_eq!(open_rank(&profile, "country_usa", "Aircraft"), 1);
        assert_eq!(open_rank(&profile, "country_usa", "Tank"), 1);
        assert_eq!(silver_lions(&profile), 150_000);
        assert_eq!(golden_eagles(&profile), 500);
        let missions = find_block(find_block(&profile, PVE_PROGRESS).unwrap(), MISSIONS).unwrap();
        let tutorial = find_block(missions, DIFFICULTY_GATING_TUTORIAL).unwrap();
        assert_eq!(bool_field(tutorial, "diff_0"), Some(true));
        assert_eq!(bool_field(tutorial, "diff_2"), Some(true));
    }

    #[test]
    fn starting_content_can_be_applied_twice() {
        let mut profile = template();
        apply_starting_content(&mut profile, &content());
        let once = profile.clone();
        apply_starting_content(&mut profile, &content());
        assert_eq!(profile, once);
    }

    #[test]
    fn the_client_profile_carries_the_nick_and_server_time() {
        let mut profile = new_profile(&template(), &content());
        profile.blocks.push(BlkBlock::new(STORE_CART));
        let answer = client_profile(&profile, "Player");
        assert_eq!(string_field(&answer, "charDrivenNick"), Some("Player"));
        assert!(int_field(&answer, "serverTime").unwrap() > 0);
        assert_eq!(string_field(&answer, "pilotIcon"), Some(DEFAULT_PILOT_ICON));
        assert!(find_block(&answer, STORE_CART).is_none());
    }

    #[test]
    fn a_profile_survives_a_binary_round_trip() {
        let profile = new_profile(&template(), &content());
        let encoded = encode_blk(&profile).unwrap();
        assert_eq!(encoded[0], LABEL_SELF_CONTAINED);
        let decoded = decode_blk(&encoded, None).unwrap();
        assert_eq!(decoded, profile);
    }

    #[test]
    fn the_real_pack_gives_reserve_vehicles() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let game = GameFiles::new(Some(folder.into()));
        let content = StartingContent::load(&game).unwrap();
        assert!(
            content.reserve_vehicles.len() > 20,
            "{:?}",
            content.reserve_vehicles.len()
        );
        assert!(content
            .reserve_vehicles
            .iter()
            .any(|vehicle| vehicle.name == "bf2c_1"));
    }
}
