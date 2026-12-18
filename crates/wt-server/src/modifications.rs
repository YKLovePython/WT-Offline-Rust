//! Vehicle modifications and weapons: the equipment catalogue, modification statuses, the
//! per-profile modification/weapon records and the refresh pass that stocks and refills
//! them.
//!
//! Ported from WT-Offline `apps/server/src/modifications` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use wt_blk::{find_param, BlkBlock, BlkValue};

use crate::datasets::{ModificationFacts, VehicleEquipment, WeaponFacts};
use crate::profile::{int_field, owned_vehicles};
use crate::profile_rules::{
    balance_of, ordered_modification_params, pay, ModificationRecord, Price, WeaponRecord,
};
use crate::research::{Refusal, RuleOutcome};

pub struct EquipmentCatalogue {
    by_vehicle: HashMap<String, VehicleEquipment>,
}

impl EquipmentCatalogue {
    pub fn new(equipment: Vec<VehicleEquipment>) -> Self {
        let by_vehicle = equipment
            .into_iter()
            .map(|mut entry| {
                entry.modifications.sort_by(|a, b| a.name.cmp(&b.name));
                entry.weapons.sort_by(|a, b| a.name.cmp(&b.name));
                (entry.vehicle.clone(), entry)
            })
            .collect();
        Self { by_vehicle }
    }

    pub fn vehicle(&self, name: &str) -> Option<&VehicleEquipment> {
        self.by_vehicle.get(name)
    }

    pub fn modification(&self, vehicle: &str, name: &str) -> Option<&ModificationFacts> {
        self.by_vehicle
            .get(vehicle)?
            .modifications
            .iter()
            .find(|modification| modification.name == name)
    }

    pub fn weapon(&self, vehicle: &str, name: &str) -> Option<&WeaponFacts> {
        self.by_vehicle
            .get(vehicle)?
            .weapons
            .iter()
            .find(|weapon| weapon.name == name)
    }
}

/// Bought by the piece (bombs, rockets): has a price and a `maxCount`, excluding custom-slot
/// containers.
pub fn is_paid_weapon(weapon: &WeaponFacts) -> bool {
    !weapon.for_custom_slot
        && (weapon.silver_lions > 0 || weapon.golden_eagles > 0)
        && weapon.max_count > 0
}

/// Comes with the vehicle: free presets still need a record so the client offers them.
pub fn is_free_weapon(weapon: &WeaponFacts) -> bool {
    weapon.silver_lions == 0 && weapon.golden_eagles == 0
}

pub fn is_researchable(modification: &ModificationFacts) -> bool {
    modification.research_points > 0
}

/// Counts towards opening the next tier: tier >= 1, researchable, not bought with golden
/// eagles and not ammunition.
pub fn counts_for_tier(modification: &ModificationFacts) -> bool {
    modification.tier >= 1
        && is_researchable(modification)
        && modification.golden_eagles == 0
        && !modification.ammunition
}

/// Zero-cost, unresearched modification; granted automatically once its prerequisites are
/// owned.
pub fn is_free(modification: &ModificationFacts) -> bool {
    modification.silver_lions == 0
        && modification.golden_eagles == 0
        && modification.open_golden_eagles == 0
        && modification.research_points == 0
}

pub fn is_counted(modification: &ModificationFacts) -> bool {
    modification.max_count > 1
}

/// `shopItemConsts ES_ITEM_STATUS_*`; the same values as the vehicle statuses.
pub struct ModuleStatus;

impl ModuleStatus {
    pub const LOCKED: i32 = 1;
    pub const CAN_RESEARCH: i32 = 2;
    pub const CAN_BUY: i32 = 8;
}

const HANGAR: &str = "hangar";
const MODIFICATIONS: &str = "modifications";
const WEAPONS: &str = "weapons";
const MODS_RESEARCH: &str = "modsResearch";
const STATUS: &str = "modStatus";
const RESEARCH_POINTS: &str = "exp";

/// Hash-indexed view over a profile's flat `hangar`, `modifications`, `weapons` and
/// `modsResearch` blocks for the duration of one refresh or action.
pub struct ProfileEquipmentIndex<'a> {
    profile: &'a mut BlkBlock,
    hangar: Option<(usize, HashMap<String, usize>)>,
    modifications: Option<(usize, HashMap<String, usize>)>,
    weapons: Option<(usize, HashMap<String, usize>)>,
    mods_research: Option<(usize, HashMap<String, usize>)>,
    removed_research: HashSet<String>,
}

impl<'a> ProfileEquipmentIndex<'a> {
    pub fn new(profile: &'a mut BlkBlock) -> Self {
        let index_block =
            |profile: &BlkBlock, name: &str| -> Option<(usize, HashMap<String, usize>)> {
                let block_index = profile.blocks.iter().position(|block| block.name == name)?;
                let map = profile.blocks[block_index]
                    .blocks
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| (entry.name.to_string_lossy().into_owned(), index))
                    .collect();
                Some((block_index, map))
            };
        let hangar = index_block(profile, HANGAR);
        let modifications = index_block(profile, MODIFICATIONS);
        let weapons = index_block(profile, WEAPONS);
        let mods_research = index_block(profile, MODS_RESEARCH);
        Self {
            profile,
            hangar,
            modifications,
            weapons,
            mods_research,
            removed_research: HashSet::new(),
        }
    }

    pub fn balance(&self) -> crate::profile_rules::Balance {
        balance_of(self.profile)
    }

    pub fn pay(&mut self, price: Price) -> bool {
        pay(self.profile, price)
    }

    fn ensure_block(&mut self, name: &str) -> usize {
        if let Some(index) = self
            .profile
            .blocks
            .iter()
            .position(|block| block.name == name)
        {
            return index;
        }
        self.profile.blocks.push(BlkBlock::new(name));
        self.profile.blocks.len() - 1
    }

    fn entry<'b>(
        profile: &'b BlkBlock,
        slot: &Option<(usize, HashMap<String, usize>)>,
        key: &str,
    ) -> Option<&'b BlkBlock> {
        let (block_index, map) = slot.as_ref()?;
        let entry_index = map.get(key)?;
        Some(&profile.blocks[*block_index].blocks[*entry_index])
    }

    fn hangar_entry(&self, vehicle: &str) -> Option<&BlkBlock> {
        Self::entry(self.profile, &self.hangar, vehicle)
    }

    fn set_hangar_param(&mut self, vehicle: &str, name: &str, value: BlkValue) {
        let Some((block_index, entry_index)) = self
            .hangar
            .as_ref()
            .and_then(|(block, map)| map.get(vehicle).map(|entry| (*block, *entry)))
        else {
            return;
        };
        let entry = &mut self.profile.blocks[block_index].blocks[entry_index];
        wt_blk::set_param(entry, name, value);
    }

    fn hangar_string(&self, vehicle: &str, name: &str) -> String {
        self.hangar_entry(vehicle)
            .and_then(|entry| find_param(entry, name))
            .and_then(|param| match &param.value {
                BlkValue::String(value) => value.as_str().map(str::to_string),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn hangar_int(&self, vehicle: &str, name: &str) -> i64 {
        self.hangar_entry(vehicle)
            .and_then(|entry| int_field(entry, name))
            .unwrap_or(0)
    }

    pub fn set_open_tier(&mut self, vehicle: &str, tier: i32) {
        self.set_hangar_param(vehicle, "tierNumber", BlkValue::Int(tier));
    }

    pub fn module_research_target(&self, vehicle: &str) -> String {
        self.hangar_string(vehicle, "investMode")
    }

    pub fn set_module_research_target(&mut self, vehicle: &str, modification: &str) {
        self.set_hangar_param(vehicle, "investMode", BlkValue::String(modification.into()));
    }

    pub fn finished_module_research(&self, vehicle: &str) -> String {
        self.hangar_string(vehicle, "investModePrev")
    }

    pub fn vehicle_excess_rp(&self, vehicle: &str) -> i64 {
        self.hangar_int(vehicle, "excessExp").max(0)
    }

    pub fn set_vehicle_excess_rp(&mut self, vehicle: &str, amount: i64) {
        self.set_hangar_param(vehicle, "excessExp", BlkValue::Int64(amount.max(0)));
    }

    pub fn owns_modification(&self, vehicle: &str, modification: &str) -> bool {
        let key = crate::profile_rules::record_name(vehicle, modification);
        self.modifications
            .as_ref()
            .is_some_and(|(_, map)| map.contains_key(&key))
    }

    pub fn modification_record(
        &self,
        vehicle: &str,
        modification: &str,
    ) -> Option<ModificationRecord> {
        let key = crate::profile_rules::record_name(vehicle, modification);
        let record = Self::entry(self.profile, &self.modifications, &key)?;
        Some(ModificationRecord {
            silver_lions_spent: int_field(record, "wpSpent").unwrap_or(0),
            golden_eagles_spent: int_field(record, "goldSpent").unwrap_or(0),
            enabled: match find_param(record, "enabled").map(|param| &param.value) {
                Some(BlkValue::Bool(value)) => *value,
                _ => true,
            },
            count: int_field(record, "count").unwrap_or(0),
        })
    }

    pub fn write_modification_record(
        &mut self,
        vehicle: &str,
        modification: &str,
        record: ModificationRecord,
    ) {
        let key = crate::profile_rules::record_name(vehicle, modification);
        let entry_index = match &self.modifications {
            Some((_, map)) => map.get(&key).copied(),
            None => None,
        };
        let entry_index = match entry_index {
            Some(index) => index,
            None => {
                let block_index = self.ensure_block(MODIFICATIONS);
                let entry_index = self.profile.blocks[block_index].blocks.len();
                self.profile.blocks[block_index]
                    .blocks
                    .push(BlkBlock::new(key.clone()));
                if let Some((_, map)) = &mut self.modifications {
                    map.insert(key, entry_index);
                } else {
                    let mut map = HashMap::new();
                    map.insert(key, entry_index);
                    self.modifications = Some((block_index, map));
                }
                entry_index
            }
        };
        let block_index = self.modifications.as_ref().expect("ensured").0;
        self.profile.blocks[block_index].blocks[entry_index].params =
            ordered_modification_params(record);
    }

    pub fn weapon_record(&self, vehicle: &str, weapon: &str) -> Option<WeaponRecord> {
        let key = format!("{vehicle}_{weapon}");
        let record = Self::entry(self.profile, &self.weapons, &key)?;
        Some(WeaponRecord {
            silver_lions_spent: int_field(record, "wpSpent").unwrap_or(0),
            golden_eagles_spent: int_field(record, "goldSpent").unwrap_or(0),
            count: int_field(record, "count").unwrap_or(0),
        })
    }

    pub fn write_weapon_record(&mut self, vehicle: &str, weapon: &str, record: WeaponRecord) {
        let key = format!("{vehicle}_{weapon}");
        let entry_index = match &self.weapons {
            Some((_, map)) => map.get(&key).copied(),
            None => None,
        };
        let entry_index = match entry_index {
            Some(index) => index,
            None => {
                let block_index = self.ensure_block(WEAPONS);
                let entry_index = self.profile.blocks[block_index].blocks.len();
                self.profile.blocks[block_index]
                    .blocks
                    .push(BlkBlock::new(key.clone()));
                if let Some((_, map)) = &mut self.weapons {
                    map.insert(key, entry_index);
                } else {
                    let mut map = HashMap::new();
                    map.insert(key, entry_index);
                    self.weapons = Some((block_index, map));
                }
                entry_index
            }
        };
        let block_index = self.weapons.as_ref().expect("ensured").0;
        let entry = &mut self.profile.blocks[block_index].blocks[entry_index];
        let mut params = Vec::new();
        if record.silver_lions_spent != 0 {
            params.push(wt_blk::BlkParam::new(
                "wpSpent",
                BlkValue::Int(record.silver_lions_spent as i32),
            ));
        }
        if record.golden_eagles_spent != 0 {
            params.push(wt_blk::BlkParam::new(
                "goldSpent",
                BlkValue::Int(record.golden_eagles_spent as i32),
            ));
        }
        if record.count != 0 {
            params.push(wt_blk::BlkParam::new(
                "count",
                BlkValue::Int64(record.count),
            ));
        }
        entry.params = params;
    }

    pub fn module_research_points(&self, vehicle: &str, modification: &str) -> i64 {
        let key = crate::profile_rules::record_name(vehicle, modification);
        if self.removed_research.contains(&key) {
            return 0;
        }
        Self::entry(self.profile, &self.mods_research, &key)
            .and_then(|entry| int_field(entry, RESEARCH_POINTS))
            .unwrap_or(0)
    }

    pub fn set_module_status(&mut self, vehicle: &str, modification: &str, status: i32) {
        let key = crate::profile_rules::record_name(vehicle, modification);
        let points = self.module_research_points(vehicle, modification);
        self.removed_research.remove(&key);
        let entry_index = match &self.mods_research {
            Some((_, map)) => map.get(&key).copied(),
            None => None,
        };
        let entry_index = match entry_index {
            Some(index) => index,
            None => {
                let block_index = self.ensure_block(MODS_RESEARCH);
                let entry_index = self.profile.blocks[block_index].blocks.len();
                self.profile.blocks[block_index]
                    .blocks
                    .push(BlkBlock::new(key.clone()));
                if let Some((_, map)) = &mut self.mods_research {
                    map.insert(key, entry_index);
                } else {
                    let mut map = HashMap::new();
                    map.insert(key, entry_index);
                    self.mods_research = Some((block_index, map));
                }
                entry_index
            }
        };
        let block_index = self.mods_research.as_ref().expect("ensured").0;
        let entry = &mut self.profile.blocks[block_index].blocks[entry_index];
        let mut params = Vec::new();
        if points != 0 {
            params.push(wt_blk::BlkParam::new(
                RESEARCH_POINTS,
                BlkValue::Int64(points),
            ));
        }
        params.push(wt_blk::BlkParam::new(STATUS, BlkValue::Int(status)));
        entry.params = params;
    }

    pub fn remove_module_research(&mut self, vehicle: &str, modification: &str) {
        let key = crate::profile_rules::record_name(vehicle, modification);
        if let Some((_, map)) = &mut self.mods_research {
            if map.remove(&key).is_some() {
                self.removed_research.insert(key);
            }
        }
    }

    pub fn flush(&mut self) {
        if self.removed_research.is_empty() {
            return;
        }
        let Some((block_index, map)) = &mut self.mods_research else {
            self.removed_research.clear();
            return;
        };
        let removed = &self.removed_research;
        let block = &mut self.profile.blocks[*block_index];
        let mut kept = Vec::with_capacity(block.blocks.len());
        for entry in block.blocks.drain(..) {
            let name = entry.name.to_string_lossy().into_owned();
            if !removed.contains(&name) {
                kept.push(entry);
            }
        }
        block.blocks = kept;
        map.clear();
        for (index, entry) in block.blocks.iter().enumerate() {
            map.insert(entry.name.to_string_lossy().into_owned(), index);
        }
        self.removed_research.clear();
    }
}

#[derive(Debug, Clone, Default)]
pub struct VehicleModuleState {
    /// The highest open tier (`hangar/<vehicle>/tierNumber`).
    pub open_tier: i32,
    /// Status of every modification the player does not own.
    pub statuses: HashMap<String, i32>,
}

fn is_owned(index: &ProfileEquipmentIndex<'_>, vehicle: &str, modification: &str) -> bool {
    index.owns_modification(vehicle, modification)
}

pub fn is_module_researched(
    index: &ProfileEquipmentIndex<'_>,
    vehicle: &str,
    modification: &ModificationFacts,
) -> bool {
    is_owned(index, vehicle, &modification.name)
        || index.module_research_points(vehicle, &modification.name) >= modification.research_points
}

pub fn are_prerequisites_owned(
    index: &ProfileEquipmentIndex<'_>,
    vehicle: &str,
    requires: &[String],
) -> bool {
    requires
        .iter()
        .all(|required| is_owned(index, vehicle, required))
}

fn open_tier_of(index: &ProfileEquipmentIndex<'_>, equipment: &VehicleEquipment) -> i32 {
    let mut tier = 1;
    while tier <= equipment.tier_requirements.len() as i32 {
        let needed = equipment
            .tier_requirements
            .get((tier - 1) as usize)
            .copied()
            .unwrap_or(0);
        let tier_modifications: Vec<&ModificationFacts> = equipment
            .modifications
            .iter()
            .filter(|modification| modification.tier == tier && counts_for_tier(modification))
            .collect();
        if tier_modifications.is_empty() {
            break;
        }
        let researched = tier_modifications
            .iter()
            .filter(|modification| is_module_researched(index, &equipment.vehicle, modification))
            .count() as i64;
        if researched < needed {
            break;
        }
        tier += 1;
    }
    tier
}

fn status_of(
    index: &ProfileEquipmentIndex<'_>,
    vehicle: &str,
    modification: &ModificationFacts,
    open_tier: i32,
) -> i32 {
    if is_researchable(modification) {
        if modification.tier > open_tier {
            return ModuleStatus::LOCKED;
        }
        return if is_module_researched(index, vehicle, modification) {
            ModuleStatus::CAN_BUY
        } else {
            ModuleStatus::CAN_RESEARCH
        };
    }
    if are_prerequisites_owned(index, vehicle, &modification.requires) {
        ModuleStatus::CAN_BUY
    } else {
        ModuleStatus::LOCKED
    }
}

pub fn vehicle_module_state(
    index: &ProfileEquipmentIndex<'_>,
    equipment: &VehicleEquipment,
) -> VehicleModuleState {
    let open_tier = open_tier_of(index, equipment);
    let mut statuses = HashMap::new();
    for modification in &equipment.modifications {
        if is_owned(index, &equipment.vehicle, &modification.name) {
            continue;
        }
        statuses.insert(
            modification.name.clone(),
            status_of(index, &equipment.vehicle, modification, open_tier),
        );
    }
    VehicleModuleState {
        open_tier,
        statuses,
    }
}

/// Status of one modification of an owned vehicle, for the research-target actions.
pub fn current_module_status(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &str,
) -> Option<i32> {
    let owned: HashSet<String> = owned_vehicles(profile).into_iter().collect();
    if !owned.contains(vehicle) {
        return None;
    }
    let equipment = catalogue.vehicle(vehicle)?;
    let index = ProfileEquipmentIndex::new(profile);
    vehicle_module_state(&index, equipment)
        .statuses
        .get(modification)
        .copied()
}

/// Choosing the modification a vehicle researches (`cln_set_researchable` with `unit` and
/// `mod`), or clearing the choice with an empty `mod`.
pub fn choose_module_research(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &str,
) -> RuleOutcome {
    if modification.is_empty() {
        if catalogue.vehicle(vehicle).is_none() || !crate::profile::owns_vehicle(profile, vehicle) {
            return Err(Refusal::BadParams);
        }
        crate::profile_rules::set_module_research_target(profile, vehicle, "");
        crate::profile_rules::set_finished_module_research(profile, vehicle, "");
        return Ok(());
    }
    if catalogue.modification(vehicle, modification).is_none() {
        return Err(Refusal::BadParams);
    }
    if current_module_status(profile, catalogue, vehicle, modification)
        != Some(ModuleStatus::CAN_RESEARCH)
    {
        return Err(Refusal::NotAvailable);
    }
    crate::profile_rules::set_module_research_target(profile, vehicle, modification);
    crate::profile_rules::set_finished_module_research(profile, vehicle, "");
    Ok(())
}

/// Putting a vehicle's banked `excessExp` into one of its modifications.
pub fn move_excess_exp_to_module(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &str,
) -> RuleOutcome {
    let Some(facts) = catalogue.modification(vehicle, modification) else {
        return Err(Refusal::BadParams);
    };
    if facts.research_points <= 0 {
        return Err(Refusal::BadParams);
    }
    if current_module_status(profile, catalogue, vehicle, modification)
        != Some(ModuleStatus::CAN_RESEARCH)
    {
        return Err(Refusal::NotAvailable);
    }
    let available = crate::profile_rules::vehicle_excess_rp(profile, vehicle);
    let before = crate::profile_rules::module_research_points(profile, vehicle, modification);
    let moved = available.min((facts.research_points - before).max(0));
    if moved <= 0 {
        return Ok(());
    }
    let remaining = available - moved;
    crate::profile_rules::set_vehicle_excess_rp(profile, vehicle, remaining);
    crate::profile_rules::set_module_research_points(
        profile,
        vehicle,
        modification,
        before + moved,
    );
    if before + moved >= facts.research_points {
        crate::profile_rules::set_module_research_target(profile, vehicle, "");
        crate::profile_rules::set_finished_module_research(profile, vehicle, "");
    } else {
        crate::profile_rules::set_module_research_target(profile, vehicle, modification);
        crate::profile_rules::set_finished_module_research(profile, vehicle, "");
    }
    Ok(())
}

/// Bring the modification state of every owned vehicle up to date.
pub fn refresh_module_state(profile: &mut BlkBlock, catalogue: &EquipmentCatalogue) {
    let auto_refill = find_param(profile, "autoRefillWeapons")
        .map(|param| match &param.value {
            BlkValue::Bool(value) => *value,
            _ => true,
        })
        .unwrap_or(true);
    let mut owned = owned_vehicles(profile);
    owned.sort();
    let mut index = ProfileEquipmentIndex::new(profile);
    for vehicle in &owned {
        let Some(equipment) = catalogue.vehicle(vehicle) else {
            continue;
        };
        stock_and_refill_equipment(&mut index, equipment, auto_refill);
        let state = vehicle_module_state(&index, equipment);
        index.set_open_tier(vehicle, state.open_tier);
        for modification in &equipment.modifications {
            let status = state.statuses.get(&modification.name).copied();
            let points = index.module_research_points(vehicle, &modification.name);
            match status {
                None => index.remove_module_research(vehicle, &modification.name),
                Some(status) if status == ModuleStatus::LOCKED && points == 0 => {
                    index.remove_module_research(vehicle, &modification.name);
                }
                Some(status) => index.set_module_status(vehicle, &modification.name, status),
            }
        }
        sync_vehicle_invest_mode(&mut index, equipment, &state);
    }
    index.flush();
}

fn sync_vehicle_invest_mode(
    index: &mut ProfileEquipmentIndex<'_>,
    equipment: &VehicleEquipment,
    state: &VehicleModuleState,
) {
    let vehicle = equipment.vehicle.as_str();
    let target = index.module_research_target(vehicle);
    if !target.is_empty()
        && state.statuses.get(&target).copied() == Some(ModuleStatus::CAN_RESEARCH)
    {
        return;
    }
    let has_any_unresearched = equipment.modifications.iter().any(|modification| {
        is_researchable(modification) && !is_module_researched(index, vehicle, modification)
    });
    if !has_any_unresearched {
        index.set_module_research_target(vehicle, "");
        index.set_vehicle_excess_rp(vehicle, 0);
        return;
    }
    let next = pick_default_researchable_module(equipment, state);
    let previous = index.finished_module_research(vehicle);
    let excess = index.vehicle_excess_rp(vehicle);
    if !previous.is_empty() || excess == 0 {
        index.set_module_research_target(vehicle, &next);
    } else {
        index.set_module_research_target(vehicle, "");
    }
}

pub fn pick_default_researchable_module(
    equipment: &VehicleEquipment,
    state: &VehicleModuleState,
) -> String {
    let mut ordered: Vec<&ModificationFacts> = equipment
        .modifications
        .iter()
        .filter(|modification| {
            is_researchable(modification)
                && state.statuses.get(&modification.name).copied()
                    == Some(ModuleStatus::CAN_RESEARCH)
        })
        .collect();
    ordered.sort_by(|a, b| a.tier.cmp(&b.tier).then_with(|| a.name.cmp(&b.name)));
    ordered
        .first()
        .map(|modification| modification.name.clone())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------
// Initial stock and `autoRefillWeapons` top-ups
// ---------------------------------------------------------------------------------------

fn prerequisites_owned_index(
    index: &ProfileEquipmentIndex<'_>,
    vehicle: &str,
    requires: &[String],
) -> bool {
    are_prerequisites_owned(index, vehicle, requires)
}

fn grant_unlocked_free_modifications(
    index: &mut ProfileEquipmentIndex<'_>,
    vehicle: &str,
    modifications: &[ModificationFacts],
) {
    loop {
        let mut progressed = false;
        for modification in modifications {
            if !is_free(modification) || index.owns_modification(vehicle, &modification.name) {
                continue;
            }
            if !prerequisites_owned_index(index, vehicle, &modification.requires) {
                continue;
            }
            let enabled = modification.default_enabled
                && !has_enabled_exclusive_peer(index, vehicle, modifications, modification);
            index.write_modification_record(
                vehicle,
                &modification.name,
                ModificationRecord {
                    silver_lions_spent: 0,
                    golden_eagles_spent: 0,
                    enabled,
                    count: modification.max_count.max(1),
                },
            );
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
}

fn has_enabled_exclusive_peer(
    index: &ProfileEquipmentIndex<'_>,
    vehicle: &str,
    modifications: &[ModificationFacts],
    modification: &ModificationFacts,
) -> bool {
    let Some(group) = &modification.exclusive_group else {
        return false;
    };
    modifications.iter().any(|peer| {
        peer.exclusive_group.as_deref() == Some(group.as_str())
            && index
                .modification_record(vehicle, &peer.name)
                .is_some_and(|record| record.enabled)
    })
}

fn grant_unlocked_free_weapons(
    index: &mut ProfileEquipmentIndex<'_>,
    vehicle: &str,
    weapons: &[WeaponFacts],
) {
    for weapon in weapons {
        if !is_free_weapon(weapon) || index.weapon_record(vehicle, &weapon.name).is_some() {
            continue;
        }
        if !prerequisites_owned_index(index, vehicle, &weapon.requires) {
            continue;
        }
        index.write_weapon_record(
            vehicle,
            &weapon.name,
            WeaponRecord {
                silver_lions_spent: 0,
                golden_eagles_spent: 0,
                count: weapon.max_count.max(1),
            },
        );
    }
}

fn affordable_units(index: &ProfileEquipmentIndex<'_>, missing: i64, unit_silver_cost: i64) -> i64 {
    if missing <= 0 {
        return 0;
    }
    if unit_silver_cost <= 0 {
        return missing;
    }
    missing.min(index.balance().silver_lions / unit_silver_cost)
}

fn stock_or_refill_counted_modification(
    index: &mut ProfileEquipmentIndex<'_>,
    vehicle: &str,
    modification: &ModificationFacts,
    auto_refill: bool,
) -> i64 {
    if !is_counted(modification) || modification.golden_eagles > 0 {
        return 0;
    }
    if !prerequisites_owned_index(index, vehicle, &modification.requires) {
        return 0;
    }
    let record = index.modification_record(vehicle, &modification.name);
    let Some(record) = record else {
        index.write_modification_record(
            vehicle,
            &modification.name,
            ModificationRecord {
                silver_lions_spent: 0,
                golden_eagles_spent: 0,
                enabled: modification.default_enabled,
                count: modification.max_count,
            },
        );
        return 0;
    };
    if !auto_refill || record.count >= modification.max_count {
        return 0;
    }
    let to_buy = affordable_units(
        index,
        modification.max_count - record.count,
        modification.silver_lions,
    );
    if to_buy <= 0 {
        return 0;
    }
    let cost = to_buy * modification.silver_lions;
    if cost > 0
        && !index.pay(Price {
            silver_lions: cost,
            golden_eagles: 0,
        })
    {
        return 0;
    }
    index.write_modification_record(
        vehicle,
        &modification.name,
        ModificationRecord {
            silver_lions_spent: record.silver_lions_spent + cost,
            count: record.count + to_buy,
            ..record
        },
    );
    cost
}

fn stock_or_refill_paid_weapon(
    index: &mut ProfileEquipmentIndex<'_>,
    vehicle: &str,
    weapon: &WeaponFacts,
    auto_refill: bool,
) -> i64 {
    if !is_paid_weapon(weapon) || weapon.golden_eagles > 0 {
        return 0;
    }
    if !prerequisites_owned_index(index, vehicle, &weapon.requires) {
        return 0;
    }
    let record = index.weapon_record(vehicle, &weapon.name);
    let Some(record) = record else {
        index.write_weapon_record(
            vehicle,
            &weapon.name,
            WeaponRecord {
                silver_lions_spent: 0,
                golden_eagles_spent: 0,
                count: weapon.max_count,
            },
        );
        return 0;
    };
    if !auto_refill || record.count >= weapon.max_count {
        return 0;
    }
    let to_buy = affordable_units(index, weapon.max_count - record.count, weapon.silver_lions);
    if to_buy <= 0 {
        return 0;
    }
    let cost = to_buy * weapon.silver_lions;
    if cost > 0
        && !index.pay(Price {
            silver_lions: cost,
            golden_eagles: 0,
        })
    {
        return 0;
    }
    index.write_weapon_record(
        vehicle,
        &weapon.name,
        WeaponRecord {
            silver_lions_spent: record.silver_lions_spent + cost,
            count: record.count + to_buy,
            ..record
        },
    );
    cost
}

/// Returns the silver lions spent on refills.
pub fn stock_and_refill_equipment(
    index: &mut ProfileEquipmentIndex<'_>,
    equipment: &VehicleEquipment,
    auto_refill: bool,
) -> i64 {
    let vehicle = equipment.vehicle.as_str();
    grant_unlocked_free_modifications(index, vehicle, &equipment.modifications);
    grant_unlocked_free_weapons(index, vehicle, &equipment.weapons);
    let mut spent = 0;
    for modification in &equipment.modifications {
        spent += stock_or_refill_counted_modification(index, vehicle, modification, auto_refill);
    }
    for weapon in &equipment.weapons {
        spent += stock_or_refill_paid_weapon(index, vehicle, weapon, auto_refill);
    }
    spent
}

/// The spare cap (`scripts weaponry/weaponryConsts.nut`).
pub const MAX_SPARE_AMOUNT: i64 = 100;

// ---------------------------------------------------------------------------------------
// Buying modifications, spares and weapon presets
// ---------------------------------------------------------------------------------------

pub struct ModificationOrder {
    pub vehicle: String,
    pub modification: String,
    /// Bought outright for golden eagles instead of after research.
    pub outright: bool,
    pub amount: i64,
    pub offered: Price,
}

struct Purchase {
    price: Price,
    amount: i64,
}

pub fn outright_price(profile: &BlkBlock, vehicle: &str, modification: &ModificationFacts) -> i64 {
    let required = modification.research_points;
    if required <= 0 || modification.open_golden_eagles <= 0 {
        return modification.open_golden_eagles;
    }
    let earned = crate::profile_rules::module_research_points(profile, vehicle, &modification.name)
        .min(required);
    (modification.open_golden_eagles * (required - earned) / required).max(1)
}

fn regular_purchase(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &ModificationFacts,
    amount: i64,
) -> Option<Purchase> {
    let record = crate::profile_rules::modification_record(profile, vehicle, &modification.name);
    if let Some(record) = record {
        if !is_counted(modification) || record.count + amount > modification.max_count {
            return None;
        }
    } else if current_module_status(profile, catalogue, vehicle, &modification.name)
        != Some(ModuleStatus::CAN_BUY)
    {
        return None;
    }
    if !is_counted(modification) && amount != 1 {
        return None;
    }
    if is_counted(modification) && amount > modification.max_count {
        return None;
    }
    Some(Purchase {
        price: Price {
            silver_lions: modification.silver_lions * amount,
            golden_eagles: modification.golden_eagles * amount,
        },
        amount,
    })
}

fn outright_purchase(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &ModificationFacts,
) -> Option<Purchase> {
    if !is_researchable(modification) || modification.open_golden_eagles <= 0 {
        return None;
    }
    let status = current_module_status(profile, catalogue, vehicle, &modification.name);
    if status != Some(ModuleStatus::CAN_RESEARCH) && status != Some(ModuleStatus::CAN_BUY) {
        return None;
    }
    Some(Purchase {
        price: Price {
            silver_lions: 0,
            golden_eagles: outright_price(profile, vehicle, modification),
        },
        amount: 1,
    })
}

fn add_to_record(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &ModificationFacts,
    purchase: &Purchase,
) {
    let record = crate::profile_rules::modification_record(profile, vehicle, &modification.name);
    let enabled = record
        .as_ref()
        .map(|record| record.enabled)
        .unwrap_or(modification.default_enabled);
    crate::profile_rules::write_modification_record(
        profile,
        vehicle,
        &modification.name,
        ModificationRecord {
            silver_lions_spent: record.as_ref().map(|r| r.silver_lions_spent).unwrap_or(0)
                + purchase.price.silver_lions,
            golden_eagles_spent: record.as_ref().map(|r| r.golden_eagles_spent).unwrap_or(0)
                + purchase.price.golden_eagles,
            enabled,
            count: record.as_ref().map(|r| r.count).unwrap_or(0) + purchase.amount,
        },
    );
    if enabled {
        disable_exclusive_group_peers(profile, catalogue, vehicle, modification);
    }
    crate::profile_rules::remove_module_research(profile, vehicle, &modification.name);
    if crate::profile_rules::module_research_target(profile, vehicle) == modification.name {
        crate::profile_rules::set_module_research_target(profile, vehicle, "");
    }
}

fn disable_exclusive_group_peers(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    active: &ModificationFacts,
) {
    let Some(group) = &active.exclusive_group else {
        return;
    };
    let Some(equipment) = catalogue.vehicle(vehicle) else {
        return;
    };
    for peer in &equipment.modifications {
        if peer.name == active.name || peer.exclusive_group.as_deref() != Some(group.as_str()) {
            continue;
        }
        let Some(record) = crate::profile_rules::modification_record(profile, vehicle, &peer.name)
        else {
            continue;
        };
        if record.enabled {
            crate::profile_rules::write_modification_record(
                profile,
                vehicle,
                &peer.name,
                ModificationRecord {
                    enabled: false,
                    ..record
                },
            );
        }
    }
}

pub fn buy_modification(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    order: &ModificationOrder,
) -> RuleOutcome {
    let Some(modification) = catalogue.modification(&order.vehicle, &order.modification) else {
        return Err(Refusal::BadParams);
    };
    if !crate::profile::owns_vehicle(profile, &order.vehicle) || order.amount < 1 {
        return Err(Refusal::BadParams);
    }
    let purchase = if order.outright {
        outright_purchase(profile, catalogue, &order.vehicle, modification)
    } else {
        regular_purchase(
            profile,
            catalogue,
            &order.vehicle,
            modification,
            order.amount,
        )
    };
    let Some(purchase) = purchase else {
        return Err(Refusal::NotAvailable);
    };
    if purchase.price.silver_lions != order.offered.silver_lions
        || purchase.price.golden_eagles != order.offered.golden_eagles
    {
        return Err(Refusal::PriceChanged);
    }
    if !crate::profile_rules::can_afford(profile, purchase.price) {
        return Err(Refusal::NotEnoughMoney);
    }
    crate::profile_rules::pay(profile, purchase.price);
    add_to_record(profile, catalogue, &order.vehicle, modification, &purchase);
    Ok(())
}

fn buy_all_entry(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    modification: &ModificationFacts,
    outright: bool,
) -> Option<Purchase> {
    let record = crate::profile_rules::modification_record(profile, vehicle, &modification.name);
    let max_amount = modification.max_count.max(1);
    if record.as_ref().map(|r| r.count).unwrap_or(0) >= max_amount {
        return None;
    }
    let mut purchase: Option<Purchase> = None;
    let open_price = if outright && is_researchable(modification) {
        outright_price(profile, vehicle, modification)
    } else {
        0
    };
    if open_price > 0 {
        purchase = Some(Purchase {
            price: Price {
                silver_lions: 0,
                golden_eagles: open_price,
            },
            amount: 1,
        });
    }
    let buyable = record.is_some()
        || current_module_status(profile, catalogue, vehicle, &modification.name)
            == Some(ModuleStatus::CAN_BUY);
    if buyable && (modification.silver_lions > 0 || modification.golden_eagles > 0) {
        if is_counted(modification) || modification.golden_eagles > 0 {
            return None;
        }
        purchase = Some(Purchase {
            price: Price {
                silver_lions: modification.silver_lions,
                golden_eagles: 0,
            },
            amount: 1,
        });
    }
    purchase
}

pub fn buy_all_modifications(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    outright: bool,
    offered: Price,
) -> RuleOutcome {
    let Some(equipment) = catalogue.vehicle(vehicle) else {
        return Err(Refusal::BadParams);
    };
    if !crate::profile::owns_vehicle(profile, vehicle) {
        return Err(Refusal::BadParams);
    }
    let modifications = equipment.modifications.clone();
    let mut purchases: Vec<(ModificationFacts, Purchase)> = Vec::new();
    for modification in &modifications {
        if let Some(purchase) = buy_all_entry(profile, catalogue, vehicle, modification, outright) {
            purchases.push((modification.clone(), purchase));
        }
    }
    let price = purchases.iter().fold(
        Price {
            silver_lions: 0,
            golden_eagles: 0,
        },
        |sum, (_, purchase)| Price {
            silver_lions: sum.silver_lions + purchase.price.silver_lions,
            golden_eagles: sum.golden_eagles + purchase.price.golden_eagles,
        },
    );
    if purchases.is_empty() {
        return Err(Refusal::NotAvailable);
    }
    if price.silver_lions != offered.silver_lions || price.golden_eagles != offered.golden_eagles {
        return Err(Refusal::PriceChanged);
    }
    if !crate::profile_rules::can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    crate::profile_rules::pay(profile, price);
    for (modification, purchase) in &purchases {
        add_to_record(profile, catalogue, vehicle, modification, purchase);
    }
    Ok(())
}

/// Switches bought modifications on or off; enabling an exclusive-group modification
/// unmounts its peers.
pub fn enable_modifications(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    switches: &[(String, String, bool)],
) -> RuleOutcome {
    for (vehicle, modification, enabled) in switches {
        let Some(record) =
            crate::profile_rules::modification_record(profile, vehicle, modification)
        else {
            continue;
        };
        if record.enabled != *enabled {
            crate::profile_rules::write_modification_record(
                profile,
                vehicle,
                modification,
                ModificationRecord {
                    enabled: *enabled,
                    ..record
                },
            );
        }
        if *enabled {
            if let Some(facts) = catalogue.modification(vehicle, modification) {
                disable_exclusive_group_peers(profile, catalogue, vehicle, facts);
            }
        }
    }
    Ok(())
}

pub fn buy_spares(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle: &str,
    amount: i64,
    offered: Price,
) -> RuleOutcome {
    let Some(spare) = catalogue
        .vehicle(vehicle)
        .and_then(|equipment| equipment.spare.as_ref())
    else {
        return Err(Refusal::BadParams);
    };
    if !crate::profile::owns_vehicle(profile, vehicle) || amount < 1 {
        return Err(Refusal::BadParams);
    }
    let owned = crate::profile_rules::vehicle_spare_count(profile, vehicle);
    if owned + amount > MAX_SPARE_AMOUNT {
        return Err(Refusal::NotAvailable);
    }
    let price = Price {
        silver_lions: spare.silver_lions * amount,
        golden_eagles: spare.golden_eagles * amount,
    };
    if price.silver_lions != offered.silver_lions || price.golden_eagles != offered.golden_eagles {
        return Err(Refusal::PriceChanged);
    }
    if !crate::profile_rules::can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    crate::profile_rules::pay(profile, price);
    crate::profile_rules::set_vehicle_spare_count(profile, vehicle, owned + amount);
    Ok(())
}

pub struct WeaponOrder {
    pub vehicle: String,
    pub weapon: String,
    pub amount: i64,
    pub offered: Price,
}

pub fn buy_weapons(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    order: &WeaponOrder,
) -> RuleOutcome {
    let Some(weapon) = catalogue.weapon(&order.vehicle, &order.weapon) else {
        return Err(Refusal::BadParams);
    };
    if !crate::profile::owns_vehicle(profile, &order.vehicle) || order.amount < 1 {
        return Err(Refusal::BadParams);
    }
    if !is_paid_weapon(weapon) {
        return Err(Refusal::NotAvailable);
    }
    if !weapon
        .requires
        .iter()
        .all(|required| crate::profile_rules::owns_modification(profile, &order.vehicle, required))
    {
        return Err(Refusal::NotAvailable);
    }
    let record = crate::profile_rules::weapon_record(profile, &order.vehicle, &order.weapon);
    let held = record.as_ref().map(|r| r.count).unwrap_or(0);
    if held + order.amount > weapon.max_count {
        return Err(Refusal::NotAvailable);
    }
    let price = Price {
        silver_lions: weapon.silver_lions * order.amount,
        golden_eagles: weapon.golden_eagles * order.amount,
    };
    if price.silver_lions != order.offered.silver_lions
        || price.golden_eagles != order.offered.golden_eagles
    {
        return Err(Refusal::PriceChanged);
    }
    if !crate::profile_rules::can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    crate::profile_rules::pay(profile, price);
    crate::profile_rules::write_weapon_record(
        profile,
        &order.vehicle,
        &order.weapon,
        WeaponRecord {
            silver_lions_spent: record.as_ref().map(|r| r.silver_lions_spent).unwrap_or(0)
                + price.silver_lions,
            golden_eagles_spent: record.as_ref().map(|r| r.golden_eagles_spent).unwrap_or(0)
                + price.golden_eagles,
            count: held + order.amount,
        },
    );
    Ok(())
}

/// Client limit (`scripts/weaponry/weaponryPresets.nut`).
pub const MAX_CUSTOM_PRESETS: usize = 20;

fn is_custom_preset_id(name: &str) -> bool {
    name.strip_prefix("custom").is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn is_empty_block(block: &BlkBlock) -> bool {
    block.params.is_empty() && block.blocks.is_empty()
}

fn has_param_type(block: &BlkBlock, name: &str, type_name: &str) -> bool {
    find_param(block, name).is_some_and(|param| param.value.type_name() == type_name)
}

fn is_valid_weapon_slot(block: &BlkBlock) -> bool {
    block.name == "Weapon"
        && block.blocks.is_empty()
        && block.params.len() == 2
        && has_param_type(block, "preset", "string")
        && has_param_type(block, "slot", "int")
}

fn is_valid_infantry_soldier(block: &BlkBlock) -> bool {
    block.name == "soldier"
        && block.params.len() == 1
        && has_param_type(block, "index", "int")
        && block.blocks.iter().all(|weapon| {
            weapon.name == "weapon"
                && weapon.blocks.is_empty()
                && weapon.params.len() == 2
                && has_param_type(weapon, "slot", "int")
                && has_param_type(weapon, "preset", "string")
        })
}

fn is_valid_preset_payload(preset: &BlkBlock) -> bool {
    preset.params.len() == 1
        && has_param_type(preset, "name", "string")
        && preset
            .blocks
            .iter()
            .all(|sub| is_valid_weapon_slot(sub) || is_valid_infantry_soldier(sub))
}

fn validate_vehicle_presets(
    profile: &BlkBlock,
    catalogue: &EquipmentCatalogue,
    vehicle_block: &BlkBlock,
) -> RuleOutcome {
    let name = vehicle_block.name.to_string_lossy().into_owned();
    if name.is_empty() || !vehicle_block.params.is_empty() || catalogue.vehicle(&name).is_none() {
        return Err(Refusal::BadParams);
    }
    if !crate::profile::owns_vehicle(profile, &name)
        || catalogue.weapon(&name, "custom_presets").is_none()
    {
        return Err(Refusal::NotAvailable);
    }
    let mut projected: std::collections::HashSet<String> =
        crate::profile_rules::vehicle_weapon_presets(profile, &name)
            .into_iter()
            .map(|preset| preset.name.to_string_lossy().into_owned())
            .collect();
    if vehicle_block.blocks.is_empty() {
        return Ok(());
    }
    for preset_block in &vehicle_block.blocks {
        let preset_name = preset_block.name.to_string_lossy().into_owned();
        if !is_custom_preset_id(&preset_name) {
            return Err(Refusal::BadParams);
        }
        if is_empty_block(preset_block) {
            projected.remove(&preset_name);
            continue;
        }
        if !is_valid_preset_payload(preset_block) {
            return Err(Refusal::BadParams);
        }
        projected.insert(preset_name);
    }
    if projected.len() <= MAX_CUSTOM_PRESETS {
        Ok(())
    } else {
        Err(Refusal::NotAvailable)
    }
}

fn apply_vehicle_presets(profile: &mut BlkBlock, vehicle_block: &BlkBlock) {
    let name = vehicle_block.name.to_string_lossy().into_owned();
    if vehicle_block.blocks.is_empty() {
        crate::profile_rules::clear_vehicle_weapon_presets(profile, &name);
        return;
    }
    for preset_block in &vehicle_block.blocks {
        if is_empty_block(preset_block) {
            crate::profile_rules::delete_vehicle_weapon_preset(
                profile,
                &name,
                &preset_block.name.to_string_lossy(),
            );
        } else {
            crate::profile_rules::upsert_vehicle_weapon_preset(profile, &name, preset_block);
        }
    }
}

pub fn save_weapon_presets(
    profile: &mut BlkBlock,
    catalogue: &EquipmentCatalogue,
    request: &BlkBlock,
) -> RuleOutcome {
    if !request.params.is_empty() || request.blocks.is_empty() {
        return Err(Refusal::BadParams);
    }
    for vehicle_block in &request.blocks {
        validate_vehicle_presets(profile, catalogue, vehicle_block)?;
    }
    for vehicle_block in &request.blocks {
        apply_vehicle_presets(profile, vehicle_block);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datasets::ModificationFacts;
    use crate::profile::{add_owned_vehicle, open_ranks_up_to, set_silver_lions};

    fn modification(
        name: &str,
        tier: i32,
        rp: i64,
        silver_lions: i64,
        max_count: i64,
        ammunition: bool,
    ) -> ModificationFacts {
        ModificationFacts {
            name: name.to_string(),
            tier,
            research_points: rp,
            silver_lions,
            golden_eagles: 0,
            open_golden_eagles: 0,
            requires: Vec::new(),
            max_count,
            ammunition,
            default_enabled: true,
            exclusive_group: None,
        }
    }

    fn equipment() -> VehicleEquipment {
        VehicleEquipment {
            vehicle: "v".to_string(),
            tier_requirements: vec![1, 0, 0, 0],
            modifications: vec![
                modification("engine", 1, 100, 1000, 1, false),
                modification("ammo", 0, 0, 10, 10, true),
                modification("free_tool", 0, 0, 0, 1, false),
            ],
            weapons: vec![
                WeaponFacts {
                    name: "default".to_string(),
                    silver_lions: 0,
                    golden_eagles: 0,
                    requires: Vec::new(),
                    max_count: 0,
                    for_custom_slot: false,
                    sum_weapons: Vec::new(),
                },
                WeaponFacts {
                    name: "bombs".to_string(),
                    silver_lions: 100,
                    golden_eagles: 0,
                    requires: Vec::new(),
                    max_count: 4,
                    for_custom_slot: false,
                    sum_weapons: Vec::new(),
                },
            ],
            spare: None,
        }
    }

    fn profile() -> BlkBlock {
        let mut profile = BlkBlock::new("");
        open_ranks_up_to(&mut profile, "country_usa", "Aircraft", 1);
        add_owned_vehicle(&mut profile, "v");
        set_silver_lions(&mut profile, 10_000);
        profile
    }

    #[test]
    fn a_refresh_stocks_free_items_and_sets_the_research_target() {
        let catalogue = EquipmentCatalogue::new(vec![equipment()]);
        let mut profile = profile();
        refresh_module_state(&mut profile, &catalogue);
        assert!(crate::profile_rules::owns_modification(
            &profile,
            "v",
            "free_tool"
        ));
        assert_eq!(
            crate::profile_rules::modification_record(&profile, "v", "free_tool")
                .unwrap()
                .count,
            1
        );
        assert_eq!(
            crate::profile_rules::modification_record(&profile, "v", "ammo")
                .unwrap()
                .count,
            10
        );
        let weapon = crate::profile_rules::weapon_record(&profile, "v", "bombs").unwrap();
        assert_eq!(weapon.count, 4);
        assert_eq!(
            crate::profile_rules::weapon_record(&profile, "v", "default")
                .unwrap()
                .count,
            1
        );
        assert_eq!(
            crate::profile_rules::module_research_points(&profile, "v", "engine"),
            0
        );
        assert_eq!(
            crate::profile_rules::module_status(&profile, "v", "engine"),
            ModuleStatus::CAN_RESEARCH
        );
        assert_eq!(
            crate::profile_rules::module_research_target(&profile, "v"),
            "engine"
        );
        assert_eq!(
            crate::profile_rules::vehicle_field(&profile, "v", "tierNumber"),
            Some(&BlkValue::Int(1))
        );
        assert_eq!(crate::profile::silver_lions(&profile), 10_000);
    }

    #[test]
    fn auto_refill_tops_up_counted_items() {
        let catalogue = EquipmentCatalogue::new(vec![equipment()]);
        let mut profile = profile();
        refresh_module_state(&mut profile, &catalogue);
        crate::profile_rules::write_modification_record(
            &mut profile,
            "v",
            "ammo",
            ModificationRecord {
                silver_lions_spent: 0,
                golden_eagles_spent: 0,
                enabled: true,
                count: 3,
            },
        );
        refresh_module_state(&mut profile, &catalogue);
        let record = crate::profile_rules::modification_record(&profile, "v", "ammo").unwrap();
        assert_eq!(record.count, 10);
        assert_eq!(record.silver_lions_spent, 70);
        assert_eq!(crate::profile::silver_lions(&profile), 9_930);

        crate::profile::set_bool(&mut profile, "autoRefillWeapons", false);
        crate::profile_rules::write_modification_record(
            &mut profile,
            "v",
            "ammo",
            ModificationRecord {
                silver_lions_spent: 70,
                golden_eagles_spent: 0,
                enabled: true,
                count: 2,
            },
        );
        refresh_module_state(&mut profile, &catalogue);
        assert_eq!(
            crate::profile_rules::modification_record(&profile, "v", "ammo")
                .unwrap()
                .count,
            2
        );
        assert_eq!(crate::profile::silver_lions(&profile), 9_930);
    }

    #[test]
    fn buying_modifications_checks_status_price_and_money() {
        let mut cannon = modification("cannon", 0, 0, 1_000, 1, false);
        cannon.open_golden_eagles = 0;
        let equipment = VehicleEquipment {
            vehicle: "v".to_string(),
            tier_requirements: vec![0, 0, 0, 0],
            modifications: vec![cannon],
            weapons: Vec::new(),
            spare: Some(crate::datasets::SparePrice {
                silver_lions: 200,
                golden_eagles: 0,
            }),
        };
        let catalogue = EquipmentCatalogue::new(vec![equipment]);
        let mut profile = profile();
        refresh_module_state(&mut profile, &catalogue);

        let wrong_price = ModificationOrder {
            vehicle: "v".to_string(),
            modification: "cannon".to_string(),
            outright: false,
            amount: 1,
            offered: Price {
                silver_lions: 999,
                golden_eagles: 0,
            },
        };
        assert_eq!(
            buy_modification(&mut profile, &catalogue, &wrong_price),
            Err(Refusal::PriceChanged)
        );
        let order = ModificationOrder {
            offered: Price {
                silver_lions: 1_000,
                golden_eagles: 0,
            },
            ..wrong_price
        };
        assert_eq!(buy_modification(&mut profile, &catalogue, &order), Ok(()));
        assert_eq!(crate::profile::silver_lions(&profile), 9_000);
        assert!(crate::profile_rules::owns_modification(
            &profile, "v", "cannon"
        ));
        assert_eq!(
            buy_modification(&mut profile, &catalogue, &order),
            Err(Refusal::NotAvailable)
        );

        assert_eq!(
            buy_spares(
                &mut profile,
                &catalogue,
                "v",
                2,
                Price {
                    silver_lions: 400,
                    golden_eagles: 0,
                }
            ),
            Ok(())
        );
        assert_eq!(crate::profile_rules::vehicle_spare_count(&profile, "v"), 2);
        assert_eq!(crate::profile::silver_lions(&profile), 8_600);
        assert_eq!(
            buy_spares(
                &mut profile,
                &catalogue,
                "v",
                99,
                Price {
                    silver_lions: 19_800,
                    golden_eagles: 0,
                }
            ),
            Err(Refusal::NotAvailable)
        );
    }

    #[test]
    fn choosing_and_moving_module_research() {
        let catalogue = EquipmentCatalogue::new(vec![equipment()]);
        let mut profile = profile();
        refresh_module_state(&mut profile, &catalogue);
        assert_eq!(
            choose_module_research(&mut profile, &catalogue, "v", "missing"),
            Err(Refusal::BadParams)
        );
        assert_eq!(
            choose_module_research(&mut profile, &catalogue, "v", "ammo"),
            Err(Refusal::NotAvailable)
        );
        assert_eq!(
            choose_module_research(&mut profile, &catalogue, "v", "engine"),
            Ok(())
        );
        assert_eq!(
            crate::profile_rules::module_research_target(&profile, "v"),
            "engine"
        );

        crate::profile_rules::set_vehicle_excess_rp(&mut profile, "v", 60);
        assert_eq!(
            move_excess_exp_to_module(&mut profile, &catalogue, "v", "engine"),
            Ok(())
        );
        assert_eq!(
            crate::profile_rules::module_research_points(&profile, "v", "engine"),
            60
        );
        assert_eq!(crate::profile_rules::vehicle_excess_rp(&profile, "v"), 0);
        assert_eq!(
            crate::profile_rules::module_research_target(&profile, "v"),
            "engine"
        );
    }
}
