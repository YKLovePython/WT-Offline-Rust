//! Pure matchmaking rank (`mrank`) calculation and deterministic BR-matched `customBots`
//! vehicle-pool selection.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-ranks.ts` and
//! `bot-aircraft-loadouts.ts` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};

use crate::datasets::{CatalogueVehicle, FlightModelPreset};
use crate::game_modes::{GameModeDeclaration, ModeDifficulty, UnitClass};
use crate::modifications::EquipmentCatalogue;

pub const COUNTRY_PREFIX: &str = "country_";

#[derive(Debug, Clone, PartialEq)]
pub struct BotAircraftLoadout {
    pub preset: String,
    pub modifications: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraftRankEntry {
    pub unit_class: Option<UnitClass>,
    pub mrank: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BotPoolEntry {
    pub name: String,
    pub country: String,
    pub weight: f64,
    pub aircraft_loadout: Option<BotAircraftLoadout>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomBotsPool {
    pub tanks: Vec<BotPoolEntry>,
    pub aircrafts: Vec<BotPoolEntry>,
    pub ships: Vec<BotPoolEntry>,
}

#[derive(Debug, Clone)]
pub struct BotPoolQuery {
    pub difficulty: ModeDifficulty,
    pub required_class: UnitClass,
    pub allowed_classes: Vec<UnitClass>,
    pub countries: Vec<String>,
    pub center_mrank: i32,
    pub min_mrank: i32,
    pub max_mrank: i32,
    pub limit_per_type: usize,
}

pub fn strip_country_prefix(country: &str) -> &str {
    country.strip_prefix(COUNTRY_PREFIX).unwrap_or(country)
}

pub fn unit_class_of_exp_class(exp_class: &str) -> Option<UnitClass> {
    let vehicle_type = crate::research::vehicle_type_of_class(exp_class)?;
    unit_class_of_vehicle_type(Some(vehicle_type))
}

pub fn unit_class_of_type_code(unit_type_code: i64) -> Option<UnitClass> {
    let vehicle_type = crate::research::vehicle_type_by_id(unit_type_code);
    unit_class_of_vehicle_type(vehicle_type)
}

fn unit_class_of_vehicle_type(vehicle_type: Option<&str>) -> Option<UnitClass> {
    match vehicle_type? {
        "Tank" => Some(UnitClass::Tank),
        "Aircraft" => Some(UnitClass::Aircraft),
        "Helicopter" => Some(UnitClass::Helicopter),
        "Ship" | "Boat" => Some(UnitClass::Ship),
        _ => None,
    }
}

pub fn vehicle_mrank(
    vehicle: &CatalogueVehicle,
    difficulty: ModeDifficulty,
    required_class: UnitClass,
) -> i32 {
    match difficulty {
        ModeDifficulty::Arcade => vehicle.economic_rank_arcade,
        ModeDifficulty::Simulator => {
            if required_class == UnitClass::Tank {
                vehicle
                    .economic_rank_tank_simulation
                    .unwrap_or(vehicle.economic_rank_simulation)
            } else {
                vehicle.economic_rank_simulation
            }
        }
        ModeDifficulty::Realistic => {
            if required_class == UnitClass::Tank {
                vehicle
                    .economic_rank_tank_historical
                    .unwrap_or(vehicle.economic_rank_historical)
            } else {
                vehicle.economic_rank_historical
            }
        }
    }
}

/// Maximum `mrank` among crafts allowed in the mode (`calcranks.nut` `filterCrafts` +
/// `specialShipsFilter`: in naval modes, aircraft above `maxShipMrank + 1` are ignored).
pub fn max_mode_mrank(
    crafts: &[CraftRankEntry],
    required_class: UnitClass,
    allowed_classes: &[UnitClass],
) -> i32 {
    let allowed: HashSet<UnitClass> = allowed_classes.iter().copied().collect();
    let matching: Vec<&CraftRankEntry> = crafts
        .iter()
        .filter(|craft| {
            craft
                .unit_class
                .is_some_and(|class| allowed.contains(&class))
        })
        .collect();
    if !matching
        .iter()
        .any(|craft| craft.unit_class == Some(required_class))
    {
        return 0;
    }
    let filtered: Vec<&CraftRankEntry> = if required_class == UnitClass::Ship {
        let max_ship = matching
            .iter()
            .filter(|craft| craft.unit_class == Some(UnitClass::Ship))
            .map(|craft| craft.mrank)
            .max()
            .unwrap_or(0);
        matching
            .into_iter()
            .filter(|craft| {
                craft.unit_class != Some(UnitClass::Aircraft) || craft.mrank <= max_ship + 1
            })
            .collect()
    } else {
        matching
    };
    filtered
        .iter()
        .map(|craft| craft.mrank.max(0))
        .max()
        .unwrap_or(0)
}

pub fn lineup_mrank(
    vehicle_names: &[String],
    by_name: &HashMap<String, CatalogueVehicle>,
    difficulty: ModeDifficulty,
    required_class: UnitClass,
    allowed_classes: &[UnitClass],
) -> i32 {
    let crafts: Vec<CraftRankEntry> = vehicle_names
        .iter()
        .filter_map(|name| {
            let vehicle = by_name.get(name)?;
            Some(CraftRankEntry {
                unit_class: unit_class_of_exp_class(&vehicle.unit_class),
                mrank: vehicle_mrank(vehicle, difficulty, required_class),
            })
        })
        .collect();
    max_mode_mrank(&crafts, required_class, allowed_classes)
}

pub fn select_custom_bots(
    vehicles: &[CatalogueVehicle],
    query: &BotPoolQuery,
    aircraft_loadouts: Option<&HashMap<String, BotAircraftLoadout>>,
) -> CustomBotsPool {
    let allowed: HashSet<UnitClass> = query.allowed_classes.iter().copied().collect();
    let mut ordered_countries: Vec<String> = Vec::new();
    for country in &query.countries {
        let prefixed = if country.starts_with(COUNTRY_PREFIX) {
            country.clone()
        } else {
            format!("{COUNTRY_PREFIX}{country}")
        };
        if !ordered_countries.contains(&prefixed) {
            ordered_countries.push(prefixed);
        }
    }
    let aircrafts = if allowed.contains(&UnitClass::Aircraft) {
        pick_category_pool(vehicles, &ordered_countries, UnitClass::Aircraft, query)
    } else {
        Vec::new()
    };
    let aircrafts = if query.required_class == UnitClass::Aircraft {
        if let Some(loadouts) = aircraft_loadouts {
            aircrafts
                .into_iter()
                .map(|mut entry| {
                    if let Some(loadout) = loadouts.get(&entry.name) {
                        entry.aircraft_loadout = Some(loadout.clone());
                    }
                    entry
                })
                .collect()
        } else {
            aircrafts
        }
    } else {
        aircrafts
    };
    CustomBotsPool {
        tanks: if allowed.contains(&UnitClass::Tank) {
            pick_category_pool(vehicles, &ordered_countries, UnitClass::Tank, query)
        } else {
            Vec::new()
        },
        aircrafts,
        ships: if allowed.contains(&UnitClass::Ship) {
            pick_category_pool(vehicles, &ordered_countries, UnitClass::Ship, query)
        } else {
            Vec::new()
        },
    }
}

fn pick_category_pool(
    vehicles: &[CatalogueVehicle],
    ordered_countries: &[String],
    category: UnitClass,
    query: &BotPoolQuery,
) -> Vec<BotPoolEntry> {
    let country_set: HashSet<&str> = ordered_countries.iter().map(String::as_str).collect();
    let eligible: Vec<&CatalogueVehicle> = vehicles
        .iter()
        .filter(|vehicle| {
            vehicle.in_tech_tree
                && !vehicle.only_shown_when_owned
                && !vehicle.premium_pack
                && !vehicle.gift
                && !vehicle.event
                && vehicle.research_type.is_none()
                && country_set.contains(vehicle.country.as_str())
                && unit_class_of_exp_class(&vehicle.unit_class) == Some(category)
        })
        .collect();
    if eligible.is_empty() {
        return Vec::new();
    }
    let mut sorted_by_closeness: Vec<&CatalogueVehicle> = eligible;
    sorted_by_closeness.sort_by(|a, b| {
        let dist_a =
            (vehicle_mrank(a, query.difficulty, query.required_class) - query.center_mrank).abs();
        let dist_b =
            (vehicle_mrank(b, query.difficulty, query.required_class) - query.center_mrank).abs();
        dist_a.cmp(&dist_b).then_with(|| a.name.cmp(&b.name))
    });
    let in_window: Vec<&CatalogueVehicle> = sorted_by_closeness
        .iter()
        .copied()
        .filter(|vehicle| {
            let mrank = vehicle_mrank(vehicle, query.difficulty, query.required_class);
            mrank >= query.min_mrank && mrank <= query.max_mrank
        })
        .collect();
    let source: Vec<&CatalogueVehicle> = if in_window.is_empty() {
        sorted_by_closeness
            .into_iter()
            .take(query.limit_per_type)
            .collect()
    } else {
        in_window
    };
    round_robin_by_country(&source, ordered_countries, query.limit_per_type)
}

fn round_robin_by_country(
    vehicles: &[&CatalogueVehicle],
    ordered_countries: &[String],
    limit: usize,
) -> Vec<BotPoolEntry> {
    let mut buckets: HashMap<&str, Vec<&CatalogueVehicle>> = HashMap::new();
    for country in ordered_countries {
        buckets.insert(country.as_str(), Vec::new());
    }
    for vehicle in vehicles {
        if let Some(bucket) = buckets.get_mut(vehicle.country.as_str()) {
            bucket.push(*vehicle);
        }
    }
    let mut out = Vec::new();
    let mut index = 0usize;
    while out.len() < limit {
        let mut added = false;
        for country in ordered_countries {
            let Some(vehicle) = buckets
                .get(country.as_str())
                .and_then(|bucket| bucket.get(index))
                .copied()
            else {
                continue;
            };
            out.push(BotPoolEntry {
                name: vehicle.name.clone(),
                country: strip_country_prefix(country).to_string(),
                weight: 1.0,
                aircraft_loadout: None,
            });
            added = true;
            if out.len() >= limit {
                break;
            }
        }
        if !added {
            break;
        }
        index += 1;
    }
    out
}

pub fn active_vehicles_for_mode(
    declaration: &GameModeDeclaration,
    slot_vehicles: &[String],
    selected_slot_vehicle: Option<&str>,
    by_name: &HashMap<String, CatalogueVehicle>,
) -> Vec<String> {
    if declaration.multi_slot != Some(false) {
        return slot_vehicles.to_vec();
    }
    let Some(selected_name) = selected_slot_vehicle else {
        return Vec::new();
    };
    let Some(selected) = by_name.get(selected_name) else {
        return Vec::new();
    };
    if unit_class_of_exp_class(&selected.unit_class) == Some(declaration.required_class) {
        vec![selected_name.to_string()]
    } else {
        Vec::new()
    }
}

pub fn is_mode_eligible_for_lineup(
    declaration: &GameModeDeclaration,
    slot_vehicles: &[String],
    selected_slot_vehicle: Option<&str>,
    by_name: &HashMap<String, CatalogueVehicle>,
) -> bool {
    if declaration.tag.is_none() && declaration.multi_slot != Some(false) {
        return true;
    }
    let active =
        active_vehicles_for_mode(declaration, slot_vehicles, selected_slot_vehicle, by_name);
    let min_mrank = declaration.min_queue_mrank.unwrap_or(0);
    let min_crafts = declaration.min_crafts_to_play.unwrap_or(1).max(0) as usize;
    let matching_count = active
        .iter()
        .filter(|name| {
            let Some(vehicle) = by_name.get(name.as_str()) else {
                return false;
            };
            if unit_class_of_exp_class(&vehicle.unit_class) != Some(declaration.required_class) {
                return false;
            }
            vehicle_mrank(vehicle, declaration.difficulty, declaration.required_class) >= min_mrank
        })
        .count();
    matching_count >= min_crafts
}

// ---------------------------------------------------------------------------------------
// Bot aircraft loadouts (`bot-aircraft-loadouts.ts`)
// ---------------------------------------------------------------------------------------

const AIR_WEAPONS: &[&str] = &["aam", "additional gun", "cannon", "machine gun"];
const STRIKE_WEAPONS: &[&str] = &["bombs", "guided bombs", "rockets", "atgm", "torpedoes"];

fn carries_weapons(preset: &FlightModelPreset, group: &[&str]) -> bool {
    preset
        .triggers
        .iter()
        .any(|trigger| group.contains(&trigger.as_str()))
}

fn required_modifications(
    vehicle: &str,
    preset: &FlightModelPreset,
    equipment: &EquipmentCatalogue,
) -> Vec<String> {
    let mut requirements: Vec<String> = preset.requires.clone();
    if let Some(weapon) = equipment.weapon(vehicle, &preset.name) {
        for requirement in &weapon.requires {
            if !requirements.contains(requirement) {
                requirements.push(requirement.clone());
            }
        }
    }
    let mut index = 0;
    while index < requirements.len() {
        let name = requirements[index].clone();
        if let Some(modification) = equipment.modification(vehicle, &name) {
            for prerequisite in &modification.requires {
                if !requirements.contains(prerequisite) {
                    requirements.push(prerequisite.clone());
                }
            }
        }
        index += 1;
    }
    requirements
}

fn choose_loadout(
    vehicle: &CatalogueVehicle,
    presets: &[&FlightModelPreset],
    equipment: &EquipmentCatalogue,
) -> Option<BotAircraftLoadout> {
    let priorities: Vec<&[&str]> = if vehicle.unit_class == "exp_fighter" {
        vec![AIR_WEAPONS]
    } else {
        vec![STRIKE_WEAPONS, AIR_WEAPONS]
    };
    let stock_default = presets.first().copied()?;
    if priorities
        .iter()
        .any(|group| carries_weapons(stock_default, group))
    {
        return None;
    }
    for group in priorities {
        let mut candidates: Vec<BotAircraftLoadout> = presets
            .iter()
            .filter(|preset| carries_weapons(preset, group))
            .map(|preset| BotAircraftLoadout {
                preset: preset.name.clone(),
                modifications: required_modifications(&vehicle.name, preset, equipment),
            })
            .collect();
        if !candidates.is_empty() {
            if let Some(index) = candidates
                .iter()
                .position(|candidate| candidate.modifications.is_empty())
            {
                return Some(candidates.remove(index));
            }
            return Some(candidates.remove(0));
        }
    }
    None
}

pub fn select_bot_aircraft_loadouts(
    vehicles: &[CatalogueVehicle],
    models: &HashMap<String, Vec<FlightModelPreset>>,
    equipment: &EquipmentCatalogue,
) -> HashMap<String, BotAircraftLoadout> {
    let mut result = HashMap::new();
    for vehicle in vehicles {
        if crate::research::vehicle_type_of_class(&vehicle.unit_class) != Some("Aircraft") {
            continue;
        }
        let Some(presets) = models.get(&vehicle.name.to_lowercase()) else {
            continue;
        };
        let presets: Vec<&FlightModelPreset> =
            presets.iter().filter(|preset| !preset.auxiliary).collect();
        if presets.is_empty() {
            continue;
        }
        if let Some(loadout) = choose_loadout(vehicle, &presets, equipment) {
            result.insert(vehicle.name.clone(), loadout);
        }
    }
    result
}
