//! Static facts extracted from the player's game data packs for the rules layer.
//!
//! Nothing here is shipped with the repository: every dataset is read from the player's own
//! `char.vromfs.bin` (vehicle prices and shop tree, unlocks, ranks, crew skills, equipment).
//!
//! Ported from WT-Offline `apps/server/src/game-data/datasets` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use wt_blk::{BlkBlock, BlkValue};

use crate::error::Result;
use crate::game::{GameFiles, ACES_PACK, CHAR_PACK, SHOP, VEHICLE_ECONOMY};
use crate::profile::{bool_field, int_field, real_field, string_field};

pub const ITEMS_PATH: &str = "config/items.blk";
pub const UNLOCKS_PATH: &str = "config/unlocks.blk";
pub const RANK_PATH: &str = "config/rank.blk";
pub const WARPOINTS_PATH: &str = "config/warpoints.blk";
pub const CREW_SKILLS_PATH: &str = "config/crew_skills.blk";
pub const MODIFICATIONS_PATH: &str = "config/modifications.blk";

fn string_list(block: &BlkBlock, name: &str) -> Vec<String> {
    block
        .params
        .iter()
        .filter(|param| param.name == name)
        .filter_map(|param| match &param.value {
            wt_blk::BlkValue::String(value) => value.as_str().map(str::to_string),
            _ => None,
        })
        .collect()
}

/// The first sub-block called `name` below `block` after walking `names`.
fn block_at<'a>(block: &'a BlkBlock, names: &[&str]) -> Option<&'a BlkBlock> {
    let mut current = block;
    for name in names {
        current = wt_blk::find_block(current, name)?;
    }
    Some(current)
}

// ---------------------------------------------------------------------------------------
// Vehicle catalogue (config/wpcost.blk + the shop tree in config/shop.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct CatalogueVehicle {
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
    pub open_cost_gold: i64,
    pub min_open_cost_gold: i64,
    /// wpcost.blk economicRank and per-difficulty matchmaking ranks.
    pub economic_rank: i32,
    pub economic_rank_arcade: i32,
    pub economic_rank_historical: i32,
    pub economic_rank_simulation: i32,
    pub economic_rank_tank_historical: Option<i32>,
    pub economic_rank_tank_simulation: Option<i32>,
}

/// Every shop entry by name (first one wins), in the order they appear in the shop tree.
pub fn shop_entries(shop: &BlkBlock) -> Vec<(String, &BlkBlock)> {
    fn walk<'a>(
        block: &'a BlkBlock,
        order: &mut Vec<(String, &'a BlkBlock)>,
        seen: &mut HashSet<String>,
    ) {
        for child in &block.blocks {
            let name = child.name.to_string_lossy().into_owned();
            if seen.insert(name.clone()) {
                order.push((name, child));
            }
            walk(child, order, seen);
        }
    }
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    for country in &shop.blocks {
        walk(country, &mut order, &mut seen);
    }
    order
}

pub fn load_vehicle_catalogue(game: &GameFiles) -> Result<Vec<CatalogueVehicle>> {
    let pack = game.pack(CHAR_PACK)?;
    let economy = pack.read_blk(VEHICLE_ECONOMY)?;
    let shop = pack.read_blk(SHOP)?;
    let entries = shop_entries(&shop);
    let by_name: HashMap<&str, &BlkBlock> = entries
        .iter()
        .map(|(name, block)| (name.as_str(), *block))
        .collect();
    let tree_order: HashMap<&str, i32> = entries
        .iter()
        .enumerate()
        .map(|(index, (name, _))| (name.as_str(), index as i32))
        .collect();

    Ok(economy
        .blocks
        .iter()
        .map(|vehicle| {
            let name = vehicle.name.to_string_lossy().into_owned();
            let shop_entry = by_name.get(name.as_str()).copied();
            let requires = non_empty(string_field(vehicle, "reqAir"));
            let research_type = non_empty(string_field(vehicle, "researchType"));
            let mut parts = Vec::new();
            let required_unlock = shop_entry.and_then(|entry| {
                parts = string_list(entry, "slaveUnit")
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect();
                non_empty(string_field(entry, "reqUnlock"))
            });
            let economic_rank = int_field(vehicle, "economicRank").unwrap_or(0) as i32;
            CatalogueVehicle {
                country: string_field(vehicle, "country").unwrap_or("").to_string(),
                unit_class: string_field(vehicle, "unitClass").unwrap_or("").to_string(),
                rank: int_field(vehicle, "rank").unwrap_or(0) as i32,
                requires,
                research_points: int_field(vehicle, "reqExp").unwrap_or(0),
                silver_lions: int_field(vehicle, "value").unwrap_or(0),
                golden_eagles: int_field(vehicle, "costGold").unwrap_or(0),
                premium_pack: bool_field(vehicle, "premPackAir").unwrap_or(false),
                gift: string_field(vehicle, "gift").is_some(),
                event: string_field(vehicle, "event").is_some(),
                research_type,
                in_tech_tree: shop_entry.is_some(),
                tree_order: tree_order.get(name.as_str()).copied().unwrap_or(-1),
                required_unlock,
                parts,
                only_shown_when_owned: shop_entry
                    .and_then(|entry| bool_field(entry, "showOnlyWhenBought"))
                    .unwrap_or(false),
                open_cost_gold: int_field(vehicle, "openCostGold").unwrap_or(0),
                min_open_cost_gold: int_field(vehicle, "minOpenCostGold").unwrap_or(0),
                economic_rank,
                economic_rank_arcade: int_field(vehicle, "economicRankArcade")
                    .map(|value| value as i32)
                    .unwrap_or(economic_rank),
                economic_rank_historical: int_field(vehicle, "economicRankHistorical")
                    .map(|value| value as i32)
                    .unwrap_or(economic_rank),
                economic_rank_simulation: int_field(vehicle, "economicRankSimulation")
                    .map(|value| value as i32)
                    .unwrap_or(economic_rank),
                economic_rank_tank_historical: int_field(vehicle, "economicRankTankHistorical")
                    .map(|value| value as i32),
                economic_rank_tank_simulation: int_field(vehicle, "economicRankTankSimulation")
                    .map(|value| value as i32),
                name,
            }
        })
        .collect())
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value.filter(|text| !text.is_empty()).map(str::to_string)
}

// ---------------------------------------------------------------------------------------
// Unlocks: purchasable prices, and the unlocks vehicles depend on
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockPrice {
    pub id: String,
    pub silver_lions: i64,
    pub golden_eagles: i64,
}

pub fn load_unlock_prices(game: &GameFiles) -> Result<Vec<UnlockPrice>> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(UNLOCKS_PATH)?;
    let mut prices = Vec::new();
    for entry in &root.blocks {
        let Some(id) = string_field(entry, "id") else {
            continue;
        };
        let silver_lions = int_field(entry, "cost").unwrap_or(0).max(0);
        let golden_eagles = int_field(entry, "costGold").unwrap_or(0).max(0);
        if silver_lions == 0 && golden_eagles == 0 {
            continue;
        }
        prices.push(UnlockPrice {
            id: id.to_string(),
            silver_lions,
            golden_eagles,
        });
    }
    Ok(prices)
}

pub const VEHICLE_UNLOCK_TYPE: &str = "aircraft";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockMode {
    pub mode_type: String,
    pub num: Option<i64>,
    pub unlocks: Vec<String>,
    pub country: Option<String>,
    pub era: Option<i64>,
    pub unit_classes: Vec<String>,
    pub rank_exactly: Option<bool>,
    pub premium: Option<bool>,
    pub clan_units: Option<bool>,
    pub has_other_conditions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockDefinition {
    pub id: String,
    pub unlock_type: String,
    pub modes: Vec<UnlockMode>,
}

pub fn load_vehicle_unlocks(game: &GameFiles) -> Result<Vec<UnlockDefinition>> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(UNLOCKS_PATH)?;
    let shop = pack.read_blk(SHOP)?;

    let mut definitions: Vec<UnlockDefinition> = Vec::new();
    let mut index_by_id: HashMap<String, usize> = HashMap::new();
    for block in &root.blocks {
        if block.name != "unlockable" {
            continue;
        }
        let Some(id) = string_field(block, "id") else {
            continue;
        };
        if index_by_id.contains_key(id) {
            continue;
        }
        let definition = UnlockDefinition {
            id: id.to_string(),
            unlock_type: string_field(block, "type").unwrap_or("").to_string(),
            modes: block
                .blocks
                .iter()
                .filter(|child| child.name == "mode")
                .map(unlock_mode)
                .collect(),
        };
        index_by_id.insert(definition.id.clone(), definitions.len());
        definitions.push(definition);
    }

    let mut roots = Vec::new();
    fn collect_required(block: &BlkBlock, out: &mut Vec<String>) {
        if let Some(unlock) = string_field(block, "reqUnlock") {
            if !unlock.is_empty() {
                out.push(unlock.to_string());
            }
        }
        for child in &block.blocks {
            collect_required(child, out);
        }
    }
    for country in &shop.blocks {
        collect_required(country, &mut roots);
    }
    for definition in &definitions {
        if definition.unlock_type == VEHICLE_UNLOCK_TYPE {
            roots.push(definition.id.clone());
        }
    }

    let mut kept: Vec<UnlockDefinition> = Vec::new();
    let mut kept_ids: HashSet<String> = HashSet::new();
    let mut pending = roots;
    while let Some(id) = pending.pop() {
        let Some(&index) = index_by_id.get(&id) else {
            continue;
        };
        if !kept_ids.insert(id) {
            continue;
        }
        let definition = definitions[index].clone();
        for mode in &definition.modes {
            pending.extend(mode.unlocks.iter().cloned());
        }
        kept.push(definition);
    }
    Ok(kept)
}

fn unlock_mode(mode: &BlkBlock) -> UnlockMode {
    UnlockMode {
        mode_type: string_field(mode, "type").unwrap_or("").to_string(),
        num: int_field(mode, "num"),
        unlocks: string_list(mode, "unlock"),
        country: string_field(mode, "country").map(str::to_string),
        era: int_field(mode, "era"),
        unit_classes: string_list(mode, "unitClass"),
        rank_exactly: bool_field(mode, "rankExactly"),
        premium: bool_field(mode, "premium"),
        clan_units: bool_field(mode, "clanUnits"),
        has_other_conditions: mode.blocks.iter().any(|child| child.name == "condition"),
    }
}

// ---------------------------------------------------------------------------------------
// Rank settings (config/rank.blk): era requirements, crew slot prices, research points rate
// ---------------------------------------------------------------------------------------

/// country -> parameter name -> vehicles needed.
pub type EraRequirements = HashMap<String, HashMap<String, i64>>;

pub fn load_era_requirements(game: &GameFiles) -> Result<EraRequirements> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(RANK_PATH)?;
    let mut requirements = HashMap::new();
    if let Some(block) = wt_blk::find_block(&root, "needBuyToOpenNextInEra") {
        for country in &block.blocks {
            let mut params = HashMap::new();
            for param in &country.params {
                if let wt_blk::BlkValue::Int(value) = &param.value {
                    params.insert(param.name.to_string_lossy().into_owned(), i64::from(*value));
                }
            }
            requirements.insert(country.name.to_string_lossy().into_owned(), params);
        }
    }
    Ok(requirements)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrewSlotPrice {
    pub silver_lions: i64,
    pub golden_eagles: i64,
}

/// Indexed by the number of crews the country has; a missing index cannot be bought.
pub fn load_crew_slot_prices(game: &GameFiles) -> Result<Vec<Option<CrewSlotPrice>>> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(RANK_PATH)?;
    let Some(block) = wt_blk::find_block(&root, "crew_slots") else {
        return Ok(Vec::new());
    };
    let mut entries: Vec<(usize, CrewSlotPrice)> = Vec::new();
    for slot in &block.blocks {
        let Some(name) = slot.name.as_str() else {
            continue;
        };
        let Some(index) = name
            .strip_prefix("slot")
            .and_then(|digits| digits.parse::<usize>().ok())
        else {
            continue;
        };
        entries.push((
            index,
            CrewSlotPrice {
                silver_lions: int_field(slot, "cost").unwrap_or(0),
                golden_eagles: int_field(slot, "costGold").unwrap_or(0),
            },
        ));
    }
    let Some(highest) = entries.iter().map(|(index, _)| *index).max() else {
        return Ok(Vec::new());
    };
    let mut prices = vec![None; highest + 1];
    for (index, price) in entries {
        prices[index] = Some(price);
    }
    Ok(prices)
}

pub fn load_research_points_per_golden_eagle(game: &GameFiles) -> Result<i64> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(WARPOINTS_PATH)?;
    Ok(int_field(&root, "playerExpToCountryFor1Gold").unwrap_or(1))
}

// ---------------------------------------------------------------------------------------
// Crew skills (config/crew_skills.blk, config/warpoints.blk, config/wpcost.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFacts {
    pub name: String,
    /// Cost of each level, index 0 = level 1.
    pub level_costs: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillPage {
    pub name: String,
    pub page_type: String,
    pub skills: Vec<SkillFacts>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillPointPack {
    pub name: String,
    pub golden_eagles: i64,
    pub points: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AceDiscountStage {
    pub percent: i64,
    pub discount: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewTrainingPrices {
    pub vehicle: String,
    pub training: i64,
    pub expert: i64,
    pub ace_golden_eagles: i64,
    pub ace_research_points: i64,
}

#[derive(Debug, Clone, Default)]
pub struct CrewSkillData {
    pub pages: Vec<SkillPage>,
    pub packs: Vec<SkillPointPack>,
    pub ace_discount_stages: Vec<AceDiscountStage>,
    pub training: Vec<CrewTrainingPrices>,
}

pub fn load_crew_skills(game: &GameFiles) -> Result<CrewSkillData> {
    let pack = game.pack(CHAR_PACK)?;
    let crew_skills = pack.read_blk(CREW_SKILLS_PATH)?;
    let warpoints = pack.read_blk(WARPOINTS_PATH)?;
    let economy = pack.read_blk(VEHICLE_ECONOMY)?;

    let pages = block_at(&crew_skills, &["crew_skills"])
        .map(|skills| {
            skills
                .blocks
                .iter()
                .map(|page| {
                    let skills = page
                        .blocks
                        .iter()
                        .map(|skill| {
                            let mut level_costs = Vec::new();
                            if let Some(levels) = wt_blk::find_block(skill, "skill_level_exp") {
                                let mut level = 1;
                                while let Some(value) = int_field(levels, &format!("level{level}"))
                                {
                                    level_costs.push(value);
                                    level += 1;
                                }
                            }
                            SkillFacts {
                                name: skill.name.to_string_lossy().into_owned(),
                                level_costs,
                            }
                        })
                        .collect();
                    SkillPage {
                        name: page.name.to_string_lossy().into_owned(),
                        page_type: string_field(page, "type").unwrap_or("").to_string(),
                        skills,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let packs = wt_blk::find_block(&warpoints, "crewSkillPointsCost")
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|pack| SkillPointPack {
                    name: pack.name.to_string_lossy().into_owned(),
                    golden_eagles: int_field(pack, "costGold").unwrap_or(0),
                    points: int_field(pack, "crewExp").unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();

    let mut ace_discount_stages: Vec<AceDiscountStage> =
        wt_blk::find_block(&warpoints, "expert_to_ace_cost_reduce")
            .map(|block| {
                block
                    .blocks
                    .iter()
                    .filter(|stage| stage.name == "stage")
                    .filter_map(|stage| {
                        let percent = int_field(stage, "percent").unwrap_or(0);
                        let discount = int_field(stage, "discount").unwrap_or(0);
                        (percent > 0 && discount > 0)
                            .then_some(AceDiscountStage { percent, discount })
                    })
                    .collect()
            })
            .unwrap_or_default();
    ace_discount_stages.sort_by_key(|stage| stage.percent);

    let training = economy
        .blocks
        .iter()
        .map(|vehicle| CrewTrainingPrices {
            vehicle: vehicle.name.to_string_lossy().into_owned(),
            training: int_field(vehicle, "trainCost").unwrap_or(0),
            expert: int_field(vehicle, "train2Cost").unwrap_or(0),
            ace_golden_eagles: int_field(vehicle, "train3Cost_gold").unwrap_or(0),
            ace_research_points: int_field(vehicle, "train3Cost_exp").unwrap_or(0),
        })
        .collect();

    Ok(CrewSkillData {
        pages,
        packs,
        ace_discount_stages,
        training,
    })
}

// ---------------------------------------------------------------------------------------
// Vehicle equipment: modifications, weapons, spare (config/wpcost.blk + modifications.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModificationFacts {
    pub name: String,
    pub tier: i32,
    pub research_points: i64,
    pub silver_lions: i64,
    pub golden_eagles: i64,
    pub open_golden_eagles: i64,
    pub requires: Vec<String>,
    pub max_count: i64,
    pub ammunition: bool,
    pub default_enabled: bool,
    pub exclusive_group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponFacts {
    pub name: String,
    pub silver_lions: i64,
    pub golden_eagles: i64,
    pub requires: Vec<String>,
    pub max_count: i64,
    pub for_custom_slot: bool,
    pub sum_weapons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparePrice {
    pub silver_lions: i64,
    pub golden_eagles: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehicleEquipment {
    pub vehicle: String,
    /// `needBuyToOpenNextInTier1..4`, index 0 = tier 1.
    pub tier_requirements: Vec<i64>,
    pub modifications: Vec<ModificationFacts>,
    pub weapons: Vec<WeaponFacts>,
    pub spare: Option<SparePrice>,
}

struct GlobalModificationMeta {
    turn_off_by_default: bool,
    bullet_group: bool,
    group: Option<String>,
}

pub fn load_vehicle_equipment(game: &GameFiles) -> Result<Vec<VehicleEquipment>> {
    let pack = game.pack(CHAR_PACK)?;
    let economy = pack.read_blk(VEHICLE_ECONOMY)?;
    let config = pack.read_blk(MODIFICATIONS_PATH)?;

    let mut mod_meta: HashMap<String, GlobalModificationMeta> = HashMap::new();
    if let Some(modifications) = wt_blk::find_block(&config, "modifications") {
        for entry in &modifications.blocks {
            let effects = wt_blk::find_block(entry, "effects");
            let bullet_group = effects.is_some_and(|effects| {
                effects
                    .params
                    .iter()
                    .any(|p| p.name == "bulletMod" || p.name == "additiveBulletMod")
                    || effects
                        .blocks
                        .iter()
                        .any(|b| b.name == "bulletMod" || b.name == "additiveBulletMod")
            });
            mod_meta.insert(
                entry.name.to_string_lossy().into_owned(),
                GlobalModificationMeta {
                    turn_off_by_default: bool_field(entry, "turn_it_off") == Some(true),
                    bullet_group,
                    group: string_field(entry, "group")
                        .filter(|group| !group.is_empty())
                        .map(str::to_string),
                },
            );
        }
    }

    Ok(economy
        .blocks
        .iter()
        .map(|vehicle| equipment_of(vehicle, &mod_meta))
        .collect())
}

fn equipment_of(
    vehicle: &BlkBlock,
    mod_meta: &HashMap<String, GlobalModificationMeta>,
) -> VehicleEquipment {
    let tier_requirements = (1..=4)
        .map(|tier| int_field(vehicle, &format!("needBuyToOpenNextInTier{tier}")).unwrap_or(0))
        .collect();
    let spare = wt_blk::find_block(vehicle, "spare").map(|spare| SparePrice {
        silver_lions: int_field(spare, "value").unwrap_or(0),
        golden_eagles: int_field(spare, "costGold").unwrap_or(0),
    });
    let modifications = wt_blk::find_block(vehicle, "modifications")
        .map(|mods| {
            mods.blocks
                .iter()
                .map(|modification| {
                    let name = modification.name.to_string_lossy().into_owned();
                    let meta = mod_meta.get(&name);
                    let ammunition = int_field(modification, "ammoCount").is_some();
                    let default_enabled = !meta.is_some_and(|meta| meta.turn_off_by_default)
                        && bool_field(modification, "isEnabledByDefaultForAddMrank")
                            .unwrap_or(true);
                    let group = string_field(modification, "group")
                        .filter(|group| !group.is_empty())
                        .map(str::to_string)
                        .or_else(|| meta.and_then(|meta| meta.group.clone()));
                    let exclusive_group =
                        if !ammunition && !meta.is_some_and(|meta| meta.bullet_group) {
                            group
                        } else {
                            None
                        };
                    ModificationFacts {
                        name,
                        tier: int_field(modification, "tier").unwrap_or(0) as i32,
                        research_points: int_field(modification, "reqExp").unwrap_or(0),
                        silver_lions: int_field(modification, "value").unwrap_or(0),
                        golden_eagles: int_field(modification, "costGold").unwrap_or(0),
                        open_golden_eagles: int_field(modification, "openCostGold").unwrap_or(0),
                        requires: string_list(modification, "reqModification"),
                        max_count: int_field(modification, "maxCount").unwrap_or(0),
                        ammunition,
                        default_enabled,
                        exclusive_group,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let weapons = wt_blk::find_block(vehicle, "weapons")
        .map(weapons_of)
        .unwrap_or_default();
    VehicleEquipment {
        vehicle: vehicle.name.to_string_lossy().into_owned(),
        tier_requirements,
        modifications,
        weapons,
        spare,
    }
}

fn weapons_of(weapons_block: &BlkBlock) -> Vec<WeaponFacts> {
    let container_requires: HashMap<String, Vec<String>> = weapons_block
        .blocks
        .iter()
        .filter(|entry| bool_field(entry, "isWeaponForCustomSlot") == Some(true))
        .map(|entry| {
            (
                entry.name.to_string_lossy().into_owned(),
                string_list(entry, "reqModification"),
            )
        })
        .collect();
    weapons_block
        .blocks
        .iter()
        .map(|entry| {
            let for_custom_slot = bool_field(entry, "isWeaponForCustomSlot") == Some(true);
            let mut requires = string_list(entry, "reqModification");
            let mut sum_weapons: Vec<String> = Vec::new();
            if let Some(sum) = wt_blk::find_block(entry, "sum_weapons") {
                for param in &sum.params {
                    let name = param.name.to_string_lossy().into_owned();
                    if !sum_weapons.contains(&name) {
                        sum_weapons.push(name.clone());
                    }
                    if let Some(inherited) = container_requires.get(&name) {
                        for required in inherited {
                            if !requires.contains(required) {
                                requires.push(required.clone());
                            }
                        }
                    }
                }
            }
            WeaponFacts {
                name: entry.name.to_string_lossy().into_owned(),
                silver_lions: int_field(entry, "value").unwrap_or(0),
                golden_eagles: int_field(entry, "costGold").unwrap_or(0),
                requires,
                max_count: int_field(entry, "maxCount").unwrap_or(0),
                for_custom_slot,
                sum_weapons,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Research efficiency (config/rank.blk + config/shop.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct ResearchEfficiencyData {
    /// Indexed by mode number N of `expBonusPercentForChildForMode<N>`.
    pub child_bonus_percent: Vec<f64>,
    /// Indexed by the rank difference.
    pub higher_rank_penalty_percent: Vec<f64>,
    pub lower_rank_penalty_percent: Vec<f64>,
    /// Vehicle type -> rank -> percent.
    pub nation_bonus_percent: HashMap<String, HashMap<i32, f64>>,
    pub nation_bonus_daily_battles: i64,
    /// The vehicle that ends each research line of `shop.blk`.
    pub line_ends: Vec<String>,
}

pub fn load_research_efficiency(game: &GameFiles) -> Result<ResearchEfficiencyData> {
    let pack = game.pack(CHAR_PACK)?;
    let rank = pack.read_blk(RANK_PATH)?;
    let shop = pack.read_blk(SHOP)?;
    let nation_bonus = wt_blk::find_block(&rank, "ExpNewNationBonus");
    let Some(daily_battles) = int_field(&rank, "expNewNationBonusDailyBattleCount") else {
        return Err(crate::error::ServerError::Message(
            "rank.blk: expNewNationBonusDailyBattleCount is missing".to_string(),
        ));
    };
    let mut nation_bonus_percent = HashMap::new();
    if let Some(block) = nation_bonus {
        for vehicle_type in &block.blocks {
            let mut ranks = HashMap::new();
            for param in &vehicle_type.params {
                let name = param.name.to_string_lossy();
                if let Some(number) = name.strip_prefix("rank") {
                    if let (Ok(rank_number), wt_blk::BlkValue::Int(value)) =
                        (number.parse::<i32>(), &param.value)
                    {
                        ranks.insert(rank_number, f64::from(*value));
                    }
                }
            }
            nation_bonus_percent.insert(vehicle_type.name.to_string_lossy().into_owned(), ranks);
        }
    }
    let mut line_ends = Vec::new();
    for country in &shop.blocks {
        for branch in &country.blocks {
            for range in branch.blocks.iter().filter(|block| block.name == "range") {
                if let Some(last) = range.blocks.last() {
                    if last.blocks.is_empty() {
                        line_ends.push(last.name.to_string_lossy().into_owned());
                    } else if let Some(first) = last.blocks.first() {
                        line_ends.push(first.name.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    Ok(ResearchEfficiencyData {
        child_bonus_percent: indexed_series(&rank, "expBonusPercentForChildForMode", "rank.blk")?,
        higher_rank_penalty_percent: indexed_series(
            &rank,
            "expPenaltyPercentForHigherRank",
            "rank.blk",
        )?,
        lower_rank_penalty_percent: indexed_series(
            &rank,
            "expPenaltyPercentForLowerRank",
            "rank.blk",
        )?,
        nation_bonus_percent,
        nation_bonus_daily_battles: daily_battles,
        line_ends,
    })
}

fn indexed_series(block: &BlkBlock, prefix: &str, file: &str) -> Result<Vec<f64>> {
    let mut values = Vec::new();
    let mut index = 0;
    while let Some(value) = real_field(block, &format!("{prefix}{index}")) {
        values.push(value);
        index += 1;
    }
    if values.is_empty() {
        return Err(crate::error::ServerError::Message(format!(
            "{file}: {prefix}0 is missing"
        )));
    }
    Ok(values)
}

// ---------------------------------------------------------------------------------------
// Vehicle repair (config/wpcost.blk, config/warpoints.blk, config/crew_skills.blk)
// ---------------------------------------------------------------------------------------

pub const REPAIR_MODES: [&str; 3] = ["Arcade", "Historical", "Simulation"];

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PerRepairMode {
    pub arcade: f64,
    pub historical: f64,
    pub simulation: f64,
}

impl PerRepairMode {
    pub fn get(&self, mode: &str) -> f64 {
        match mode {
            "Arcade" => self.arcade,
            "Historical" => self.historical,
            "Simulation" => self.simulation,
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VehicleRepair {
    pub name: String,
    pub cost: PerRepairMode,
    pub cost_per_min: PerRepairMode,
    pub free_repairs: i64,
    pub time_hours: PerRepairMode,
    /// -1 when the data has none (the client's default).
    pub no_crew_time_hours: PerRepairMode,
    /// Modifications with a repair cost coefficient.
    pub mod_coefs: HashMap<String, PerRepairMode>,
}

#[derive(Debug, Clone, Default)]
pub struct CrewRepairSkill {
    pub max_level: i64,
    pub uses_specializations: bool,
    pub specialization_adds: [f64; 4],
    /// The highest vehicle rank a `groundService/repairRank` level covers, index = level - 1.
    pub ranks_by_qualification: Vec<i64>,
    pub min_qualification: i64,
}

#[derive(Debug, Clone, Default)]
pub struct VehicleRepairData {
    pub vehicles: Vec<VehicleRepair>,
    pub no_crew_time_mul: f64,
    pub crew_skill: CrewRepairSkill,
}

fn per_mode(vehicle: &BlkBlock, prefix: &str, missing: f64) -> PerRepairMode {
    let value = |mode: &str| {
        let value = real_field(vehicle, &format!("{prefix}{mode}"))
            .or_else(|| int_field(vehicle, &format!("{prefix}{mode}")).map(|v| v as f64));
        match value {
            Some(value) => value.max(0.0),
            None => missing,
        }
    };
    PerRepairMode {
        arcade: value("Arcade"),
        historical: value("Historical"),
        simulation: value("Simulation"),
    }
}

pub fn load_vehicle_repair(game: &GameFiles) -> Result<VehicleRepairData> {
    let pack = game.pack(CHAR_PACK)?;
    let warpoints = pack.read_blk(WARPOINTS_PATH)?;
    let economy = pack.read_blk(VEHICLE_ECONOMY)?;
    let crew_skills = pack.read_blk(CREW_SKILLS_PATH)?;
    let default_free_repairs = int_field(&warpoints, "freeRepairs").unwrap_or(0);
    let mut vehicles = Vec::new();
    for vehicle in &economy.blocks {
        let cost = per_mode(vehicle, "repairCost", 0.0);
        if cost.arcade <= 0.0 && cost.historical <= 0.0 && cost.simulation <= 0.0 {
            continue;
        }
        let mut mod_coefs = HashMap::new();
        if let Some(mods) = wt_blk::find_block(vehicle, "modifications") {
            for modification in &mods.blocks {
                let base = real_field(modification, "repairCostCoef")
                    .or_else(|| int_field(modification, "repairCostCoef").map(|v| v as f64));
                let coefficient =
                    |mode: &str| match real_field(modification, &format!("repairCostCoef{mode}"))
                        .or_else(|| {
                            int_field(modification, &format!("repairCostCoef{mode}"))
                                .map(|v| v as f64)
                        }) {
                        Some(value) => value,
                        None => base.unwrap_or(0.0),
                    };
                let coefs = PerRepairMode {
                    arcade: coefficient("Arcade"),
                    historical: coefficient("Historical"),
                    simulation: coefficient("Simulation"),
                };
                if coefs.arcade != 0.0 || coefs.historical != 0.0 || coefs.simulation != 0.0 {
                    mod_coefs.insert(modification.name.to_string_lossy().into_owned(), coefs);
                }
            }
        }
        vehicles.push(VehicleRepair {
            name: vehicle.name.to_string_lossy().into_owned(),
            cost,
            cost_per_min: per_mode(vehicle, "repairCostPerMin", 0.0),
            free_repairs: int_field(vehicle, "freeRepairs")
                .unwrap_or(default_free_repairs)
                .max(0),
            time_hours: per_mode(vehicle, "repairTimeHrs", 0.0),
            no_crew_time_hours: per_mode(vehicle, "repairTimeHrsNoCrew", -1.0),
            mod_coefs,
        });
    }
    Ok(VehicleRepairData {
        vehicles,
        no_crew_time_mul: real_field(&warpoints, "rTimeNoCrewMul")
            .or_else(|| int_field(&warpoints, "rTimeNoCrewMul").map(|v| v as f64))
            .unwrap_or(1.0),
        crew_skill: crew_repair_skill(&crew_skills),
    })
}

fn crew_repair_skill(crew_skills: &BlkBlock) -> CrewRepairSkill {
    let skills = wt_blk::find_block(crew_skills, "crew_skills").unwrap_or(crew_skills);
    let ground_service = wt_blk::find_block(skills, "groundService");
    let repair = ground_service.and_then(|block| wt_blk::find_block(block, "repair"));
    let qualification = ground_service.and_then(|block| wt_blk::find_block(block, "repairRank"));
    let levels = repair.and_then(|block| wt_blk::find_block(block, "skill_level_exp"));
    let ranks = wt_blk::find_block(crew_skills, "repair_ranks");
    let mut ranks_by_qualification = Vec::new();
    if let Some(ranks) = ranks {
        let mut level = 1;
        while let Some(value) = int_field(ranks, &format!("rank{level}")) {
            ranks_by_qualification.push(value);
            level += 1;
        }
    }
    let uses_specializations = repair.is_some_and(|repair| {
        repair.params.iter().any(|param| {
            param.name == "use_specializations" && matches!(param.value, BlkValue::Bool(true))
        })
    });
    let mut specialization_adds = [0.0; 4];
    for (index, slot) in specialization_adds.iter_mut().enumerate() {
        let name = format!("specialization{}_add", index + 1);
        *slot = real_field(crew_skills, &name)
            .or_else(|| int_field(crew_skills, &name).map(|v| v as f64))
            .unwrap_or(0.0);
    }
    CrewRepairSkill {
        max_level: levels
            .map(|levels| levels.params.len() as i64)
            .or_else(|| int_field(crew_skills, "max_skill_level"))
            .unwrap_or(0),
        uses_specializations,
        specialization_adds,
        ranks_by_qualification,
        min_qualification: qualification
            .and_then(|block| int_field(block, "min_skill_level"))
            .unwrap_or(0),
    }
}

// ---------------------------------------------------------------------------------------
// Countries (config/shop.blk top-level blocks)
// ---------------------------------------------------------------------------------------

pub fn load_shop_countries(game: &GameFiles) -> Result<Vec<String>> {
    let pack = game.pack(CHAR_PACK)?;
    let shop = pack.read_blk(SHOP)?;
    Ok(shop
        .blocks
        .iter()
        .map(|country| country.name.to_string_lossy().into_owned())
        .collect())
}

// ---------------------------------------------------------------------------------------
// Multiplayer missions (config/mislist.blk + mis.vromfs.bin)
// ---------------------------------------------------------------------------------------

pub const MISSION_LIST_PATH: &str = "config/mislist.blk";
const MISSION_FOLDER: &str = "gamedata/missions/";
pub const AIR_HISTORICAL_MISSION_FOLDER: &str = "gamedata/missions/cta/planes/historical/";

#[derive(Debug, Clone, Default)]
pub struct MissionCategory {
    pub name: String,
    pub flags: HashMap<String, bool>,
    pub missions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirfieldRankLayout {
    pub tier: String,
    pub min_mrank: i32,
    pub max_mrank: i32,
}

#[derive(Debug, Clone)]
pub struct MissionHeader {
    pub name: String,
    pub path: String,
    pub level: Option<String>,
    pub mission_type: Option<String>,
    pub environment: Option<String>,
    pub weather: Option<String>,
    pub loc_name: Option<String>,
    pub postfix: Option<String>,
    pub country_axis: Option<String>,
    pub country_allies: Option<String>,
    pub time_limit: Option<f64>,
    pub allowed_unit_types: HashMap<String, bool>,
    pub difficulty_overrides: Vec<String>,
    pub player_slots_team_a: usize,
    pub player_slots_team_b: usize,
    pub mission_params: Vec<wt_blk::BlkParam>,
    pub difficulty_params: HashMap<String, Vec<wt_blk::BlkParam>>,
    pub airfield_layouts: Vec<AirfieldRankLayout>,
    pub airfield_layout_problem: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MultiplayerMissions {
    pub categories: Vec<MissionCategory>,
    pub missions: HashMap<String, MissionHeader>,
}

fn bool_fields(block: &BlkBlock) -> HashMap<String, bool> {
    block
        .params
        .iter()
        .filter_map(|param| match &param.value {
            BlkValue::Bool(value) => Some((param.name.to_string_lossy().into_owned(), *value)),
            _ => None,
        })
        .collect()
}

fn optional_string(block: Option<&BlkBlock>, name: &str) -> Option<String> {
    block
        .and_then(|block| string_field(block, name))
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn scalar_params(block: Option<&BlkBlock>) -> Vec<wt_blk::BlkParam> {
    block
        .map(|block| {
            block
                .params
                .iter()
                .filter(|param| {
                    matches!(
                        param.value,
                        BlkValue::String(_)
                            | BlkValue::Int(_)
                            | BlkValue::Real(_)
                            | BlkValue::Bool(_)
                    )
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_multiplayer_missions(game: &GameFiles) -> Result<MultiplayerMissions> {
    let char_pack = game.pack(CHAR_PACK)?;
    let mis_pack = game.pack(crate::game::MIS_PACK)?;
    let mislist = char_pack.read_blk(MISSION_LIST_PATH)?;
    let Some(section) = block_at(&mislist, &["skirmish"]) else {
        return Err(crate::error::ServerError::Message(format!(
            "{MISSION_LIST_PATH} has no \"skirmish\" block"
        )));
    };
    let categories: Vec<MissionCategory> = section
        .blocks
        .iter()
        .map(|block| MissionCategory {
            name: block.name.to_string_lossy().into_owned(),
            flags: bool_fields(block),
            missions: string_list(block, "m"),
        })
        .collect();

    let paths = mis_pack.paths();
    let known_paths: std::collections::HashSet<&str> = paths.iter().map(String::as_str).collect();
    let mut path_by_lower_name: HashMap<String, String> = HashMap::new();
    let mut repeated: std::collections::HashSet<String> = std::collections::HashSet::new();
    for path in &paths {
        if !path.starts_with(MISSION_FOLDER) || !path.ends_with(".blk") {
            continue;
        }
        let Some(start) = path.rfind('/') else {
            continue;
        };
        let name = &path[start + 1..path.len() - ".blk".len()];
        if path_by_lower_name.contains_key(name) {
            repeated.insert(name.to_string());
        }
        path_by_lower_name.insert(name.to_string(), path.clone());
    }
    for name in repeated {
        path_by_lower_name.remove(&name);
    }

    let mut missions: HashMap<String, MissionHeader> = HashMap::new();
    let mut airfield_cache: HashMap<String, (Vec<AirfieldRankLayout>, Option<String>)> =
        HashMap::new();
    for category in &categories {
        for name in &category.missions {
            if missions.contains_key(name) {
                continue;
            }
            let Some(path) = path_by_lower_name.get(&name.to_lowercase()) else {
                return Err(crate::error::ServerError::Message(format!(
                    "mission {name} ({MISSION_LIST_PATH}) has no file in mis.vromfs.bin"
                )));
            };
            let document = mis_pack.read_blk(path)?;
            let (airfield_layouts, airfield_layout_problem) =
                if path.starts_with(AIR_HISTORICAL_MISSION_FOLDER) {
                    read_airfield_layouts(&mis_pack, &document, &known_paths, &mut airfield_cache)
                } else {
                    (Vec::new(), None)
                };
            let header = read_mission_header(
                name,
                path,
                &document,
                airfield_layouts,
                airfield_layout_problem,
            );
            missions.insert(name.clone(), header);
        }
    }
    Ok(MultiplayerMissions {
        categories,
        missions,
    })
}

fn read_mission_header(
    name: &str,
    path: &str,
    document: &BlkBlock,
    airfield_layouts: Vec<AirfieldRankLayout>,
    airfield_layout_problem: Option<String>,
) -> MissionHeader {
    let settings = block_at(document, &["mission_settings"]);
    let mission = block_at(document, &["mission_settings", "mission"]);
    let sub_blocks = mission
        .map(|mission| {
            mission
                .blocks
                .iter()
                .filter(|block| block.name == "mission")
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let difficulty_overrides: Vec<String> = sub_blocks
        .iter()
        .filter_map(|block| string_field(block, "difficulty").map(str::to_string))
        .collect();
    let mut difficulty_params = HashMap::new();
    for block in &sub_blocks {
        if let Some(difficulty) = string_field(block, "difficulty") {
            difficulty_params.insert(difficulty.to_string(), scalar_params(Some(block)));
        }
    }
    let slots = |name: &str| {
        block_at(settings.unwrap_or(document), &[name])
            .map(|block| string_list(block, "wing").len())
            .unwrap_or(0)
    };
    MissionHeader {
        name: name.to_string(),
        path: path.to_string(),
        level: optional_string(mission, "level"),
        mission_type: optional_string(mission, "type"),
        environment: optional_string(mission, "environment"),
        weather: optional_string(mission, "weather"),
        loc_name: optional_string(mission, "locName"),
        postfix: optional_string(mission, "postfix"),
        country_axis: optional_string(mission, "country_axis"),
        country_allies: optional_string(mission, "country_allies"),
        time_limit: mission.and_then(|mission| real_field(mission, "timeLimit")),
        allowed_unit_types: block_at(
            document,
            &["mission_settings", "mission", "allowedUnitTypes"],
        )
        .map(bool_fields)
        .unwrap_or_default(),
        difficulty_overrides,
        player_slots_team_a: slots("player"),
        player_slots_team_b: slots("player_teamB"),
        mission_params: scalar_params(mission),
        difficulty_params,
        airfield_layouts,
        airfield_layout_problem,
    }
}

fn read_airfield_layouts(
    mis_pack: &crate::game::GamePack,
    mission: &BlkBlock,
    known_paths: &std::collections::HashSet<&str>,
    cache: &mut HashMap<String, (Vec<AirfieldRankLayout>, Option<String>)>,
) -> (Vec<AirfieldRankLayout>, Option<String>) {
    let mut layouts = Vec::new();
    let Some(imports) = block_at(mission, &["imports"]) else {
        return (layouts, None);
    };
    for entry in &imports.blocks {
        let Some(path) = string_field(entry, "file").map(str::to_lowercase) else {
            continue;
        };
        if !path.ends_with("/airfields_part.blk") {
            continue;
        }
        let part = match cache.get(&path) {
            Some(part) => part.clone(),
            None => {
                let part = read_airfield_part(mis_pack, &path, known_paths);
                cache.insert(path.clone(), part.clone());
                part
            }
        };
        if part.1.is_some() {
            return part;
        }
        layouts.extend(part.0);
    }
    (layouts, None)
}

fn read_airfield_part(
    mis_pack: &crate::game::GamePack,
    path: &str,
    known_paths: &std::collections::HashSet<&str>,
) -> (Vec<AirfieldRankLayout>, Option<String>) {
    if !known_paths.contains(path) {
        return (Vec::new(), Some(format!("missing {path}")));
    }
    let Ok(part) = mis_pack.read_blk(path) else {
        return (Vec::new(), Some(format!("unreadable {path}")));
    };
    let mut layouts = Vec::new();
    let Some(imports) = block_at(&part, &["imports"]) else {
        return (layouts, None);
    };
    for layout in &imports.blocks {
        let Some(file) = string_field(layout, "file").map(str::to_lowercase) else {
            continue;
        };
        let Some(tier) = airfield_tier(&file) else {
            continue;
        };
        if !known_paths.contains(file.as_str()) {
            return (Vec::new(), Some(format!("missing {file}")));
        }
        let range = wt_blk::find_param(layout, "rankRange").map(|param| &param.value);
        let Some(BlkValue::IPoint2([min, max])) = range else {
            return (
                Vec::new(),
                Some(format!("invalid rankRange for {file} in {path}")),
            );
        };
        if *min < 0 || max < min {
            return (
                Vec::new(),
                Some(format!("invalid rankRange for {file} in {path}")),
            );
        }
        layouts.push(AirfieldRankLayout {
            tier: tier.to_string(),
            min_mrank: *min,
            max_mrank: *max,
        });
    }
    (layouts, None)
}

/// `/template_airfields_(low|mid|high|top)_ranks.blk` -> the tier word.
fn airfield_tier(file: &str) -> Option<&str> {
    let marker = "/template_airfields_";
    let index = file.rfind(marker)?;
    let rest = &file[index + marker.len()..];
    let tier = rest.strip_suffix("_ranks.blk")?;
    ["low", "mid", "high", "top"]
        .contains(&tier)
        .then_some(tier)
}

// ---------------------------------------------------------------------------------------
// Battle economy (config/wpcost.blk, config/warpoints.blk, config/rank.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EconomyDifficulty {
    Arcade,
    Historical,
    Simulation,
}

impl EconomyDifficulty {
    pub const ALL: [Self; 3] = [Self::Arcade, Self::Historical, Self::Simulation];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arcade => "arcade",
            Self::Historical => "historical",
            Self::Simulation => "simulation",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerDifficulty {
    pub arcade: f64,
    pub historical: f64,
    pub simulation: f64,
}

impl PerDifficulty {
    pub fn get(self, difficulty: EconomyDifficulty) -> f64 {
        match difficulty {
            EconomyDifficulty::Arcade => self.arcade,
            EconomyDifficulty::Historical => self.historical,
            EconomyDifficulty::Simulation => self.simulation,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleEconomy {
    pub unit_class: String,
    pub exp_mul: f64,
    pub reward_mul: PerDifficulty,
    pub battle_time_award: PerDifficulty,
    pub timed_award: PerDifficulty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillBonusMetric {
    Kills,
    Damage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillBonusLevel {
    pub level: i32,
    pub bonus_percent: f64,
    pub threshold: f64,
    pub metric: SkillBonusMetric,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BattleEconomyData {
    pub vehicles: HashMap<String, VehicleEconomy>,
    pub kill_silver_lions: f64,
    pub ai_kill_k: f64,
    pub win_k: f64,
    pub defeat_k: f64,
    pub premium_silver_lions_mul: f64,
    pub premium_research_mul: f64,
    pub talisman_research_mul: f64,
    pub silver_lions_class_factors: HashMap<String, f64>,
    pub research_class_factors: HashMap<String, f64>,
    pub research_per_second_win: f64,
    pub research_per_second_playing: f64,
    pub crew_exp_mul: PerDifficulty,
    pub free_research_divisor: f64,
    pub skill_bonus: HashMap<String, Vec<SkillBonusLevel>>,
}

fn number_field(block: &BlkBlock, name: &str) -> Option<f64> {
    match wt_blk::find_param(block, name).map(|param| &param.value)? {
        BlkValue::Int(value) => Some(f64::from(*value)),
        BlkValue::Real(value) => Some(f64::from(*value)),
        _ => None,
    }
}

fn required_number(block: &BlkBlock, file: &str, name: &str) -> Result<f64> {
    number_field(block, name)
        .ok_or_else(|| crate::error::ServerError::Message(format!("{file}: {name} is missing")))
}

fn number_map(block: Option<&BlkBlock>) -> HashMap<String, f64> {
    block
        .map(|block| {
            block
                .params
                .iter()
                .filter_map(|param| match &param.value {
                    BlkValue::Real(value) => {
                        Some((param.name.to_string_lossy().into_owned(), f64::from(*value)))
                    }
                    BlkValue::Int(value) => {
                        Some((param.name.to_string_lossy().into_owned(), f64::from(*value)))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn per_difficulty(block: &BlkBlock, prefix: &str, fallback: f64) -> PerDifficulty {
    let value =
        |suffix: &str| number_field(block, &format!("{prefix}{suffix}")).unwrap_or(fallback);
    PerDifficulty {
        arcade: value("Arcade"),
        historical: value("Historical"),
        simulation: value("Simulation"),
    }
}

fn vehicle_economy(vehicle: &BlkBlock) -> VehicleEconomy {
    VehicleEconomy {
        unit_class: string_field(vehicle, "unitClass").unwrap_or("").to_string(),
        exp_mul: number_field(vehicle, "expMul").unwrap_or(1.0),
        reward_mul: per_difficulty(vehicle, "rewardMul", 1.0),
        battle_time_award: per_difficulty(vehicle, "battleTimeAward", 0.0),
        timed_award: per_difficulty(vehicle, "timedAward", 0.0),
    }
}

fn skill_bonus_table(block: Option<&BlkBlock>) -> HashMap<String, Vec<SkillBonusLevel>> {
    let mut table = HashMap::new();
    let Some(block) = block else {
        return table;
    };
    for event in &block.blocks {
        let mut levels = Vec::new();
        for level in &event.blocks {
            let Some(index) = level
                .name
                .as_str()
                .and_then(|name| name.strip_prefix("BonusLevel"))
                .and_then(|digits| digits.parse::<i32>().ok())
            else {
                continue;
            };
            let Some(bonus_percent) = number_field(level, "bonusPercent") else {
                continue;
            };
            let kills = number_field(level, "kills");
            let damage = number_field(level, "damage");
            let (threshold, metric) = match (kills, damage) {
                (Some(kills), _) => (kills, SkillBonusMetric::Kills),
                (None, Some(damage)) => (damage, SkillBonusMetric::Damage),
                (None, None) => continue,
            };
            levels.push(SkillBonusLevel {
                level: index,
                bonus_percent,
                threshold,
                metric,
            });
        }
        levels.sort_by_key(|level| level.level);
        table.insert(event.name.to_string_lossy().into_owned(), levels);
    }
    table
}

pub fn load_battle_economy(game: &GameFiles) -> Result<BattleEconomyData> {
    let pack = game.pack(CHAR_PACK)?;
    let wpcost = pack.read_blk(VEHICLE_ECONOMY)?;
    let warpoints = pack.read_blk(WARPOINTS_PATH)?;
    let rank = pack.read_blk(RANK_PATH)?;
    Ok(BattleEconomyData {
        vehicles: wpcost
            .blocks
            .iter()
            .map(|vehicle| {
                (
                    vehicle.name.to_string_lossy().into_owned(),
                    vehicle_economy(vehicle),
                )
            })
            .collect(),
        kill_silver_lions: required_number(&warpoints, "warpoints.blk", "aKill")?,
        ai_kill_k: required_number(&warpoints, "warpoints.blk", "aiKillK")?,
        win_k: required_number(&warpoints, "warpoints.blk", "winK")?,
        defeat_k: required_number(&warpoints, "warpoints.blk", "defeatK")?,
        premium_silver_lions_mul: required_number(&warpoints, "warpoints.blk", "wpMultiplier")?,
        premium_research_mul: required_number(&rank, "rank.blk", "xpMultiplier")?,
        talisman_research_mul: required_number(&rank, "rank.blk", "goldPlaneExpMul")?,
        silver_lions_class_factors: number_map(wt_blk::find_block(&warpoints, "units")),
        research_class_factors: number_map(wt_blk::find_block(&rank, "units")),
        research_per_second_win: required_number(&rank, "rank.blk", "expForVictoryVersusPerSec")?,
        research_per_second_playing: required_number(
            &rank,
            "rank.blk",
            "expForPlayingVersusPerSec",
        )?,
        crew_exp_mul: PerDifficulty {
            arcade: required_number(&rank, "rank.blk", "crew_exp_mul_arcade")?,
            historical: required_number(&rank, "rank.blk", "crew_exp_mul_historical")?,
            simulation: required_number(&rank, "rank.blk", "crew_exp_mul_simulation")?,
        },
        free_research_divisor: required_number(&rank, "rank.blk", "denominateFreeExp")?,
        skill_bonus: skill_bonus_table(wt_blk::find_block(&rank, "ExpSkillBonus")),
    })
}

// ---------------------------------------------------------------------------------------
// Battle spawn rules (aces gameplay.blk + char wpcost/warpoints)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportPlaneUnit {
    pub unit_name: String,
    pub weapon: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupportPlanePreset {
    pub kill_streak_tag: String,
    pub min_mrank: i32,
    pub max_mrank: i32,
    pub spawn_score_to_show: f64,
    pub spawn_score_to_use: f64,
    pub units: HashMap<String, SupportPlaneUnit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrikeUcav {
    pub country: String,
    pub unit_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomSpawnUnit {
    pub unit_name: String,
    pub add_modifications: Vec<String>,
    pub force_weapon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomSpawnGroup {
    pub name: String,
    pub min_player_mrank: i32,
    pub max_diff_between_top_unit_and_session_rank: i32,
    pub mranks_count: i32,
    pub units: Vec<RandomSpawnUnit>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpawnScoreParameterSet {
    pub parameters: HashMap<String, f64>,
    pub class_costs: HashMap<String, f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpawnScoreRules {
    pub common: HashMap<String, f64>,
    pub tank_historical: SpawnScoreParameterSet,
    pub overrides: Vec<OverrideSpawnScoreParams>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OverrideSpawnScoreParams {
    pub parameters: HashMap<String, f64>,
    pub class_costs: HashMap<String, f64>,
    pub min_mrank: i32,
    pub max_mrank: i32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BattleSpawnRulesData {
    pub support_planes: HashMap<String, Vec<SupportPlanePreset>>,
    pub strike_ucavs: Vec<StrikeUcav>,
    pub spawn_score: SpawnScoreRules,
    pub random_spawn_units: HashMap<String, HashMap<String, Vec<RandomSpawnGroup>>>,
}

fn numeric_params(block: Option<&BlkBlock>) -> HashMap<String, f64> {
    number_map(block)
}

fn spawn_score_params(block: Option<&BlkBlock>) -> SpawnScoreParameterSet {
    SpawnScoreParameterSet {
        parameters: numeric_params(block),
        class_costs: numeric_params(
            block.and_then(|b| wt_blk::find_block(b, "respawn_cost_mul_by_exp_class")),
        ),
    }
}

fn extract_spawn_score(root: Option<&BlkBlock>) -> SpawnScoreRules {
    let tank_historical = root.and_then(|root| wt_blk::find_block(root, "TankHistorical"));
    let overrides = tank_historical
        .and_then(|block| wt_blk::find_block(block, "override_params_by_session_rank"))
        .map(|block| {
            block
                .blocks
                .iter()
                .map(|entry| {
                    let params = spawn_score_params(Some(entry));
                    OverrideSpawnScoreParams {
                        parameters: params.parameters,
                        class_costs: params.class_costs,
                        min_mrank: number_field(entry, "minMRank")
                            .map(|value| value as i32)
                            .unwrap_or(-1),
                        max_mrank: number_field(entry, "maxMRank")
                            .map(|value| value as i32)
                            .unwrap_or(-1),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    SpawnScoreRules {
        common: numeric_params(root),
        tank_historical: spawn_score_params(tank_historical),
        overrides,
    }
}

fn extract_support_planes(root: Option<&BlkBlock>) -> HashMap<String, Vec<SupportPlanePreset>> {
    let mut by_event = HashMap::new();
    let Some(root) = root else {
        return by_event;
    };
    for event_blk in &root.blocks {
        let mut presets = Vec::new();
        for preset in &event_blk.blocks {
            if preset.name != "UnitPreset" {
                continue;
            }
            let range = wt_blk::find_param(preset, "rankRange").map(|param| &param.value);
            let spawn_score_to_use = number_field(preset, "spawnScoreToUse");
            let (Some(BlkValue::IPoint2([min, max])), Some(spawn_score_to_use)) =
                (range, spawn_score_to_use)
            else {
                continue;
            };
            let mut units = HashMap::new();
            for country_blk in &preset.blocks {
                let Some(name) = country_blk.name.as_str() else {
                    continue;
                };
                if !name.starts_with("country_") {
                    continue;
                }
                let unit_name = string_field(country_blk, "unitName").unwrap_or("");
                let weapon = string_field(country_blk, "weapon").unwrap_or("");
                if !unit_name.is_empty() && !weapon.is_empty() {
                    units.insert(
                        name.to_string(),
                        SupportPlaneUnit {
                            unit_name: unit_name.to_string(),
                            weapon: weapon.to_string(),
                        },
                    );
                }
            }
            presets.push(SupportPlanePreset {
                kill_streak_tag: string_field(preset, "killStreakTagName")
                    .unwrap_or("")
                    .to_string(),
                min_mrank: *min,
                max_mrank: *max,
                spawn_score_to_show: number_field(preset, "spawnScoreToShow")
                    .unwrap_or(spawn_score_to_use),
                spawn_score_to_use,
                units,
            });
        }
        if !presets.is_empty() {
            by_event.insert(event_blk.name.to_string_lossy().into_owned(), presets);
        }
    }
    by_event
}

fn extract_strike_ucavs(wpcost_blocks: &[BlkBlock]) -> Vec<StrikeUcav> {
    wpcost_blocks
        .iter()
        .filter_map(|unit_blk| {
            let name = unit_blk.name.as_str()?;
            let country = string_field(unit_blk, "country").unwrap_or("");
            let is_ucav = name.starts_with("ucav_") && name.ends_with("_killstreak");
            (is_ucav && country.starts_with("country_")).then(|| StrikeUcav {
                country: country.to_string(),
                unit_name: name.to_string(),
            })
        })
        .collect()
}

fn extract_random_spawn_units(
    root: Option<&BlkBlock>,
) -> HashMap<String, HashMap<String, Vec<RandomSpawnGroup>>> {
    let mut by_event = HashMap::new();
    let Some(root) = root else {
        return by_event;
    };
    for event_blk in &root.blocks {
        let mut by_country = HashMap::new();
        for country_blk in &event_blk.blocks {
            let Some(country_name) = country_blk.name.as_str() else {
                continue;
            };
            if !country_name.starts_with("country_") {
                continue;
            }
            let groups: Vec<RandomSpawnGroup> = country_blk
                .blocks
                .iter()
                .filter_map(|group_blk| {
                    let units: Vec<RandomSpawnUnit> = group_blk
                        .blocks
                        .iter()
                        .map(|unit_blk| RandomSpawnUnit {
                            unit_name: unit_blk.name.to_string_lossy().into_owned(),
                            add_modifications: string_list(unit_blk, "addModification"),
                            force_weapon: string_field(unit_blk, "forceWeapon")
                                .filter(|value| !value.is_empty())
                                .map(str::to_string),
                        })
                        .collect();
                    if units.is_empty() {
                        return None;
                    }
                    Some(RandomSpawnGroup {
                        name: group_blk.name.to_string_lossy().into_owned(),
                        min_player_mrank: number_field(group_blk, "minPlayerMRank")
                            .map(|value| value as i32)
                            .unwrap_or(0),
                        max_diff_between_top_unit_and_session_rank: number_field(
                            group_blk,
                            "maxDiffBetweenTopUnitAndSessionRank",
                        )
                        .map(|value| value as i32)
                        .unwrap_or(0),
                        mranks_count: number_field(group_blk, "mRanksCount")
                            .map(|value| value as i32)
                            .unwrap_or(0),
                        units,
                    })
                })
                .collect();
            if !groups.is_empty() {
                by_country.insert(country_name.to_string(), groups);
            }
        }
        by_event.insert(event_blk.name.to_string_lossy().into_owned(), by_country);
    }
    by_event
}

pub fn load_battle_spawn_rules(game: &GameFiles) -> Result<BattleSpawnRulesData> {
    let aces = game.pack(ACES_PACK)?;
    let char_pack = game.pack(CHAR_PACK)?;
    let gameplay = aces.read_blk("config/gameplay.blk")?;
    let wpcost = char_pack.read_blk(VEHICLE_ECONOMY)?;
    let warpoints = char_pack.read_blk(WARPOINTS_PATH)?;
    Ok(BattleSpawnRulesData {
        support_planes: extract_support_planes(wt_blk::find_block(
            &gameplay,
            "missionSupportPlane",
        )),
        strike_ucavs: extract_strike_ucavs(&wpcost.blocks),
        spawn_score: extract_spawn_score(wt_blk::find_block(&warpoints, "respawn_points")),
        random_spawn_units: extract_random_spawn_units(wt_blk::find_block(
            &gameplay,
            "RandomSpawnUnits",
        )),
    })
}

// ---------------------------------------------------------------------------------------
// Battle streaks (config/unlocks.blk unlockable type "streak")
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum StreakValue {
    String(String),
    Number(f64),
    Bool(bool),
}

impl StreakValue {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// JavaScript `String(value)` as the upstream code uses it for ids and postfixes.
    pub fn to_js_string(&self) -> String {
        match self {
            Self::String(value) => value.clone(),
            Self::Number(value) => {
                if value.fract() == 0.0 {
                    format!("{}", *value as i64)
                } else {
                    format!("{value}")
                }
            }
            Self::Bool(value) => value.to_string(),
        }
    }
}

pub type StreakParams = HashMap<String, Vec<StreakValue>>;

#[derive(Debug, Clone, PartialEq)]
pub struct StreakCondition {
    pub condition_type: String,
    pub params: StreakParams,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreakMode {
    pub mode_type: String,
    pub params: StreakParams,
    pub conditions: Vec<StreakCondition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreakStage {
    pub param: f64,
    pub wp: [f64; 3],
    pub exp: [f64; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreakDefinition {
    pub id: String,
    pub hidden: bool,
    pub after_flight: bool,
    pub multi_stage: bool,
    pub wp: [f64; 3],
    pub exp: [f64; 3],
    pub stage: Option<StreakStage>,
    pub wp_a: [f64; 3],
    pub wp_b: [f64; 3],
    pub exp_a: [f64; 3],
    pub exp_b: [f64; 3],
    pub mode: Option<StreakMode>,
}

fn streak_values_of(value: &BlkValue) -> Vec<StreakValue> {
    match value {
        BlkValue::String(value) => value
            .as_str()
            .map(|text| vec![StreakValue::String(text.to_string())])
            .unwrap_or_default(),
        BlkValue::Int(value) => vec![StreakValue::Number(f64::from(*value))],
        BlkValue::Real(value) => vec![StreakValue::Number(f64::from(*value))],
        BlkValue::Bool(value) => vec![StreakValue::Bool(*value)],
        BlkValue::Point3(values) => values
            .iter()
            .map(|value| StreakValue::Number(f64::from(*value)))
            .collect(),
        BlkValue::IPoint3(values) => values
            .iter()
            .map(|value| StreakValue::Number(f64::from(*value)))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn streak_params_of(block: &BlkBlock) -> StreakParams {
    let mut params: StreakParams = HashMap::new();
    for param in &block.params {
        params
            .entry(param.name.to_string_lossy().into_owned())
            .or_default()
            .extend(streak_values_of(&param.value));
    }
    params
}

pub fn unlock_mode_of(block: &BlkBlock) -> StreakMode {
    let params = streak_params_of(block);
    let mode_type = params
        .get("type")
        .and_then(|values| values.first())
        .and_then(StreakValue::as_str)
        .unwrap_or("")
        .to_string();
    let conditions = block
        .blocks
        .iter()
        .filter(|child| child.name == "condition")
        .map(|condition| {
            let params = streak_params_of(condition);
            let condition_type = params
                .get("type")
                .and_then(|values| values.first())
                .and_then(StreakValue::as_str)
                .unwrap_or("")
                .to_string();
            StreakCondition {
                condition_type,
                params,
            }
        })
        .collect();
    StreakMode {
        mode_type,
        params,
        conditions,
    }
}

fn per_difficulty_values(values: Option<&Vec<StreakValue>>) -> [f64; 3] {
    let numbers: Vec<f64> = values
        .map(|values| values.iter().filter_map(StreakValue::as_number).collect())
        .unwrap_or_default();
    if numbers.len() >= 3 {
        [numbers[0], numbers[1], numbers[2]]
    } else {
        let single = numbers.first().copied().unwrap_or(0.0);
        [single, single, single]
    }
}

pub fn load_battle_streaks(game: &GameFiles) -> Result<Vec<StreakDefinition>> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(UNLOCKS_PATH)?;
    let mut definitions = Vec::new();
    for block in &root.blocks {
        if block.name != "unlockable" {
            continue;
        }
        let params = streak_params_of(block);
        let kind = params
            .get("type")
            .and_then(|values| values.first())
            .and_then(StreakValue::as_str);
        let Some(id) = params
            .get("id")
            .and_then(|values| values.first())
            .and_then(StreakValue::as_str)
        else {
            continue;
        };
        if kind != Some("streak") {
            continue;
        }
        let stage = block.blocks.iter().find(|child| child.name == "stage");
        let stage_params = stage.map(streak_params_of);
        let stage_param = stage_params
            .as_ref()
            .and_then(|params| params.get("param"))
            .and_then(|values| values.first())
            .and_then(StreakValue::as_number);
        let mode = block.blocks.iter().find(|child| child.name == "mode");
        let flag = |name: &str| {
            params
                .get(name)
                .and_then(|values| values.first())
                .and_then(StreakValue::as_bool)
                == Some(true)
        };
        definitions.push(StreakDefinition {
            id: id.to_string(),
            hidden: flag("hidden"),
            after_flight: flag("isAfterFlight"),
            multi_stage: flag("isMultiStage"),
            wp: per_difficulty_values(params.get("amount_warpoints")),
            exp: per_difficulty_values(params.get("amount_exp")),
            stage: stage_params.as_ref().and_then(|stage_params| {
                stage_param.map(|param| StreakStage {
                    param,
                    wp: per_difficulty_values(stage_params.get("amount_warpoints")),
                    exp: per_difficulty_values(stage_params.get("amount_exp")),
                })
            }),
            wp_a: per_difficulty_values(params.get("wpA")),
            wp_b: per_difficulty_values(params.get("wpB")),
            exp_a: per_difficulty_values(params.get("expA")),
            exp_b: per_difficulty_values(params.get("expB")),
            mode: mode.map(unlock_mode_of),
        });
    }
    Ok(definitions)
}

// ---------------------------------------------------------------------------------------
// Flight-model presets (aces.vromfs.bin gamedata/flightmodels/*.blk)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightModelPreset {
    pub name: String,
    pub auxiliary: bool,
    pub triggers: Vec<String>,
    pub requires: Vec<String>,
}

fn read_mounts(model: &BlkBlock) -> HashMap<i32, HashMap<String, BlkBlock>> {
    let mut slots = HashMap::new();
    let Some(weapon_slots) = wt_blk::find_block(model, "WeaponSlots") else {
        return slots;
    };
    for slot in &weapon_slots.blocks {
        if slot.name != "WeaponSlot" {
            continue;
        }
        let Some(index) = number_field(slot, "index").map(|value| value as i32) else {
            continue;
        };
        let mut choices = HashMap::new();
        for mount in &slot.blocks {
            if let Some(name) = string_field(mount, "name") {
                choices.insert(name.to_string(), mount.clone());
            }
        }
        slots.insert(index, choices);
    }
    slots
}

fn read_preset_weapons(
    block: &BlkBlock,
    mounts: &HashMap<i32, HashMap<String, BlkBlock>>,
    requires: &mut HashSet<String>,
    triggers: &mut HashSet<String>,
    visited: &mut HashSet<(i32, String)>,
) {
    for weapon in &block.blocks {
        if weapon.name != "Weapon" && weapon.name != "DependentWeaponPreset" {
            continue;
        }
        if let Some(trigger) = string_field(weapon, "trigger") {
            triggers.insert(trigger.to_string());
        }
        let Some(slot) = number_field(weapon, "slot").map(|value| value as i32) else {
            continue;
        };
        let Some(preset) = string_field(weapon, "preset") else {
            continue;
        };
        let Some(mount) = mounts.get(&slot).and_then(|choices| choices.get(preset)) else {
            continue;
        };
        let key = (slot, preset.to_string());
        if !visited.insert(key) {
            continue;
        }
        for requirement in string_list(mount, "reqModification") {
            requires.insert(requirement);
        }
        read_preset_weapons(mount, mounts, requires, triggers, visited);
    }
}

fn flight_model_preset_name(path: &str) -> Option<&str> {
    path.strip_prefix("gamedata/flightmodels/")?
        .strip_suffix(".blk")
        .filter(|name| !name.is_empty() && !name.contains('/'))
}

pub fn load_flight_model_presets_for(
    game: &GameFiles,
    wanted: Option<&HashSet<String>>,
) -> Result<HashMap<String, Vec<FlightModelPreset>>> {
    let pack = game.pack(ACES_PACK)?;
    let files: Vec<String> = pack.paths();
    let file_set: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut payloads: HashMap<String, BlkBlock> = HashMap::new();
    let mut result = HashMap::new();
    for file in &files {
        let Some(unit) = flight_model_preset_name(file) else {
            continue;
        };
        if let Some(wanted) = wanted {
            if !wanted.contains(&unit.to_lowercase()) {
                continue;
            }
        }
        let model = pack.read_blk(file)?;
        let Some(presets) = wt_blk::find_block(&model, "weapon_presets") else {
            continue;
        };
        if presets.blocks.is_empty() {
            continue;
        }
        let mounts = read_mounts(&model);
        let mut entries = Vec::new();
        for preset in &presets.blocks {
            let Some(name) = string_field(preset, "name") else {
                continue;
            };
            let path = string_field(preset, "blk").map(str::to_lowercase);
            let payload = if let Some(path) = &path {
                if let Some(payload) = payloads.get(path) {
                    Some(payload)
                } else if file_set.contains(path.as_str()) {
                    let payload = pack.read_blk(path)?;
                    payloads.insert(path.clone(), payload);
                    payloads.get(path)
                } else {
                    None
                }
            } else {
                None
            };
            let mut requires: HashSet<String> =
                string_list(preset, "reqModification").into_iter().collect();
            let mut triggers: HashSet<String> = HashSet::new();
            if let Some(payload) = payload {
                let mut visited = HashSet::new();
                read_preset_weapons(payload, &mounts, &mut requires, &mut triggers, &mut visited);
            }
            let auxiliary = wt_blk::find_block(preset, "tags")
                .and_then(|tags| bool_field(tags, "aux"))
                == Some(true);
            entries.push(FlightModelPreset {
                name: name.to_string(),
                auxiliary,
                triggers: triggers.into_iter().collect(),
                requires: requires.into_iter().collect(),
            });
        }
        result.insert(unit.to_lowercase(), entries);
    }
    Ok(result)
}

pub fn load_flight_model_presets(
    game: &GameFiles,
) -> Result<HashMap<String, Vec<FlightModelPreset>>> {
    load_flight_model_presets_for(game, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_game() -> Option<GameFiles> {
        let folder = std::env::var_os("WT_GAME_DIR")?;
        Some(GameFiles::new(Some(folder.into())))
    }

    #[test]
    fn the_real_pack_gives_a_catalogue_and_a_shop_order() {
        let Some(game) = real_game() else {
            return;
        };
        let vehicles = load_vehicle_catalogue(&game).unwrap();
        assert!(vehicles.len() > 1000, "{}", vehicles.len());
        let p26 = vehicles.iter().find(|v| v.name == "p-26a_34_m2").unwrap();
        assert_eq!(p26.country, "country_usa");
        assert_eq!(p26.unit_class, "exp_fighter");
        assert!(p26.in_tech_tree);
        assert!(p26.tree_order >= 0);
        let shop = game.pack(CHAR_PACK).unwrap().read_blk(SHOP).unwrap();
        let entries = shop_entries(&shop);
        assert!(entries.iter().any(|(name, _)| name == "aviation"));
        let order: Vec<usize> = vehicles
            .iter()
            .filter(|v| v.in_tech_tree)
            .map(|v| v.tree_order as usize)
            .collect();
        assert!(order.windows(2).any(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_real_pack_gives_unlocks_ranks_and_prices() {
        let Some(game) = real_game() else {
            return;
        };
        let prices = load_unlock_prices(&game).unwrap();
        assert!(!prices.is_empty());
        assert!(prices
            .iter()
            .any(|price| price.silver_lions > 0 || price.golden_eagles > 0));
        let unlocks = load_vehicle_unlocks(&game).unwrap();
        assert!(unlocks.len() > 20, "{}", unlocks.len());
        assert!(unlocks.iter().any(|u| u.unlock_type == VEHICLE_UNLOCK_TYPE));
        let eras = load_era_requirements(&game).unwrap();
        assert!(eras.contains_key("country_usa"));
        let slots = load_crew_slot_prices(&game).unwrap();
        assert!(!slots.is_empty());
        assert!(slots[0].is_some());
        let rate = load_research_points_per_golden_eagle(&game).unwrap();
        assert!(rate > 0);
    }

    #[test]
    fn the_real_pack_gives_crew_skills_equipment_and_efficiency() {
        let Some(game) = real_game() else {
            return;
        };
        let skills = load_crew_skills(&game).unwrap();
        assert!(!skills.pages.is_empty());
        assert!(skills.training.iter().any(|t| t.vehicle == "p-26a_34_m2"));
        let equipment = load_vehicle_equipment(&game).unwrap();
        let p26 = equipment
            .iter()
            .find(|equipment| equipment.vehicle == "p-26a_34_m2")
            .unwrap();
        assert!(!p26.modifications.is_empty());
        assert_eq!(p26.tier_requirements.len(), 4);
        let efficiency = load_research_efficiency(&game).unwrap();
        assert!(efficiency.nation_bonus_daily_battles > 0);
        assert!(!efficiency.line_ends.is_empty());
        let _ = string_list(&BlkBlock::new(""), "x");
    }
}
