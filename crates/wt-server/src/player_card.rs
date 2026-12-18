//! Player card actions and the profile showcase: title, pilot appearance, the saved showcase
//! and the per-user terse info.
//!
//! Ported from WT-Offline `apps/server/src/player-card` and
//! `apps/server/src/profile/profile-appearance.ts` (AGPL-3.0-or-later).

use std::collections::{BTreeMap, HashSet};

use wt_blk::{ensure_block, find_block, find_block_mut, set_param, BlkBlock, BlkParam, BlkValue};

use crate::profile::{earned_unlocks, set_int, set_string, string_field};
use crate::profile_rules::trained_pairs;
use crate::research::{Refusal, RuleOutcome, TechTree};

pub const APPEARANCE_FIELDS: [&str; 3] = ["pilotIcon", "background", "frame"];
pub const DEFAULT_PILOT_ICON: &str = "cardicon_default";
const TITLE: &str = "title";
const APPEARANCE: &str = "pilotAppearance";
const SHOWCASE: &str = "wtoShowcase";
const CURRENT: &str = "current";
const ACE_OF_SPADES: &str = "ace_of_spades";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Appearance {
    pub pilot_icon: Option<String>,
    pub background: Option<String>,
    pub frame: Option<String>,
}

pub fn chosen_title(profile: &BlkBlock) -> String {
    string_field(profile, TITLE).unwrap_or("").to_string()
}

pub fn set_chosen_title(profile: &mut BlkBlock, title: &str) {
    set_string(profile, TITLE, title);
}

pub fn appearance(profile: &BlkBlock) -> Appearance {
    let block = find_block(profile, APPEARANCE);
    let field = |name: &str| -> Option<String> {
        block
            .and_then(|block| string_field(block, name))
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let mut result = Appearance {
        pilot_icon: field("pilotIcon"),
        background: field("background"),
        frame: field("frame"),
    };
    if result.pilot_icon.is_none() {
        if let Some(legacy) = string_field(profile, "pilotIcon") {
            if !legacy.is_empty() {
                result.pilot_icon = Some(legacy.to_string());
            }
        }
    }
    result
}

pub fn set_appearance(profile: &mut BlkBlock, field: &str, image: &str) {
    if !APPEARANCE_FIELDS.contains(&field) {
        return;
    }
    let block = ensure_block(profile, APPEARANCE);
    set_string(block, field, image);
}

pub fn choose_title(profile: &mut BlkBlock, title: &str) -> RuleOutcome {
    if !title.is_empty() && !earned_unlocks(profile).iter().any(|unlock| unlock == title) {
        return Err(Refusal::NotAvailable);
    }
    set_chosen_title(profile, title);
    Ok(())
}

pub fn save_appearance(profile: &mut BlkBlock, choices: &[(String, String)]) -> RuleOutcome {
    let known: Vec<(&str, &str)> = choices
        .iter()
        .filter(|(field, _)| APPEARANCE_FIELDS.contains(&field.as_str()))
        .map(|(field, image)| (field.as_str(), image.as_str()))
        .collect();
    if known.is_empty() {
        return Err(Refusal::BadParams);
    }
    for (field, image) in known {
        set_appearance(profile, field, image);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Showcase
// ---------------------------------------------------------------------------------------

const SHOWCASE_TYPES: [&str; 10] = [
    "favorite_mode",
    "battle_hardened",
    "favorite_unit",
    "unit_collector",
    "medalist",
    "achievement_hunter",
    ACE_OF_SPADES,
    "atomic_ace",
    "peacemaker",
    "tank_footballer",
];

fn stored_fields(showcase_type: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match showcase_type {
        "favorite_mode" => &[("favoriteMode", "mode")],
        "battle_hardened" => &[("battleHardenedMode", "h_mode")],
        "favorite_unit" => &[
            ("favoriteUnit", "unit"),
            ("favoriteUnitDifficulty", "difficulty"),
        ],
        "unit_collector" => &[("unitCollectorFavorites", "units")],
        "medalist" => &[("medals", "medals")],
        "achievement_hunter" => &[("achievements", "achievements")],
        ACE_OF_SPADES | "atomic_ace" | "peacemaker" | "tank_footballer" => &[],
        _ => return None,
    })
}

fn default_fields(showcase_type: &str) -> Vec<BlkParam> {
    if showcase_type == "favorite_unit" {
        vec![
            BlkParam::new("unit", BlkValue::String("".into())),
            BlkParam::new("difficulty", BlkValue::String("arcade".into())),
        ]
    } else {
        Vec::new()
    }
}

pub fn current_showcase(profile: &BlkBlock) -> String {
    find_block(profile, SHOWCASE)
        .and_then(|block| string_field(block, CURRENT))
        .unwrap_or("")
        .to_string()
}

pub fn saved_showcases(profile: &BlkBlock) -> Vec<BlkBlock> {
    find_block(profile, SHOWCASE)
        .map(|block| block.blocks.clone())
        .unwrap_or_default()
}

/// Replace the fields of one showcase type and make it the current one.
pub fn write_showcase(profile: &mut BlkBlock, showcase_type: &str, fields: Vec<BlkParam>) {
    let showcase = ensure_block(profile, SHOWCASE);
    set_string(showcase, CURRENT, showcase_type);
    let entry = ensure_block(showcase, showcase_type);
    entry.params = fields;
}

pub fn save_showcase(profile: &mut BlkBlock, request: &BlkBlock) -> RuleOutcome {
    let Some(showcase_type) = string_field(request, "showcaseType") else {
        return Err(Refusal::BadParams);
    };
    let Some(fields) = stored_fields(showcase_type) else {
        return Err(Refusal::BadParams);
    };
    let stored: Vec<BlkParam> = request
        .params
        .iter()
        .filter_map(|param| {
            let name = param.name.as_str()?;
            let field = fields
                .iter()
                .find(|(request_name, _)| *request_name == name)?
                .1;
            Some(BlkParam::new(field, param.value.clone()))
        })
        .collect();
    let showcase_type = showcase_type.to_string();
    write_showcase(profile, &showcase_type, stored);
    if showcase_type == ACE_OF_SPADES {
        let filter = request
            .blocks
            .iter()
            .find(|block| block.name == "acedUnitsFilter");
        let saved_filter = filter
            .map(|filter| {
                let mut block = BlkBlock::new("acedUnitsFilter");
                block.params = filter.params.clone();
                block
            })
            .unwrap_or_else(|| BlkBlock::new("acedUnitsFilter"));
        if let Some(showcase) = find_block_mut(profile, SHOWCASE) {
            if let Some(saved) = showcase
                .blocks
                .iter_mut()
                .find(|block| block.name == ACE_OF_SPADES)
            {
                saved.blocks = vec![saved_filter];
            }
        }
    }
    Ok(())
}

/// The `cln_get_showcases` answer: `current:t` and one block per showcase type.
pub fn showcases_answer(profile: &BlkBlock, tech_tree: &TechTree) -> BlkBlock {
    let mut answer = BlkBlock::new("");
    set_string(&mut answer, CURRENT, &current_showcase(profile));
    answer.blocks = SHOWCASE_TYPES
        .iter()
        .map(|showcase_type| client_view(profile, tech_tree, showcase_type))
        .collect();
    answer
}

/// The current showcase for `cln_get_users_terse_info`.
pub fn current_showcase_view(profile: &BlkBlock, tech_tree: &TechTree) -> (String, BlkBlock) {
    let showcase_type = current_showcase(profile);
    let mut showcase = client_view(profile, tech_tree, &showcase_type);
    showcase.name = "showcase".into();
    (showcase_type, showcase)
}

fn client_view(profile: &BlkBlock, tech_tree: &TechTree, showcase_type: &str) -> BlkBlock {
    let saved = saved_showcases(profile)
        .into_iter()
        .find(|block| block.name == showcase_type);
    if showcase_type != ACE_OF_SPADES {
        let params = saved.map(|block| block.params).unwrap_or_default();
        let defaults: Vec<BlkParam> = default_fields(showcase_type)
            .into_iter()
            .filter(|field| !params.iter().any(|param| param.name == field.name))
            .collect();
        let mut block = BlkBlock::new(showcase_type);
        block.params = defaults;
        block.params.extend(params);
        return block;
    }
    let filter = saved.and_then(|block| {
        block
            .blocks
            .into_iter()
            .find(|filter| filter.name == "acedUnitsFilter")
    });
    let chosen: Option<HashSet<String>> = filter.as_ref().map(|filter| {
        filter
            .params
            .iter()
            .filter_map(|param| match &param.value {
                BlkValue::String(value) => {
                    let country = param
                        .name
                        .as_str()?
                        .strip_prefix("country_")
                        .unwrap_or(param.name.as_str().unwrap_or(""));
                    Some(format!("{}/{country}", value.as_str()?))
                }
                _ => None,
            })
            .collect()
    });
    let mut shown: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    let mut hidden: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    for (key, count) in aced_vehicle_counts(profile, tech_tree) {
        let Some((unit_type, country)) = key.split_once('/') else {
            continue;
        };
        let is_shown = chosen.as_ref().is_none_or(|chosen| chosen.contains(&key));
        let target = if is_shown { &mut shown } else { &mut hidden };
        target
            .entry(unit_type.to_string())
            .or_default()
            .insert(country.to_string(), count);
    }
    let mut block = BlkBlock::new(showcase_type);
    block.blocks = vec![
        count_block("aced_units", &shown),
        count_block("aced_units_hidden", &hidden),
    ];
    block
}

fn aced_vehicle_counts(profile: &BlkBlock, tech_tree: &TechTree) -> BTreeMap<String, i64> {
    let mut aced: HashSet<String> = HashSet::new();
    if let Some(crews) = find_block(profile, "crews") {
        for crew in &crews.blocks {
            let is_crew = crew
                .name
                .as_str()
                .and_then(|name| name.strip_prefix('c'))
                .is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                });
            if !is_crew {
                continue;
            }
            for (vehicle, spec) in trained_pairs(crew) {
                if spec >= 2 {
                    aced.insert(vehicle);
                }
            }
        }
    }
    let mut counts = BTreeMap::new();
    for name in aced {
        let Some(vehicle) = tech_tree.vehicle(&name) else {
            continue;
        };
        let Some(unit_type) = showcase_unit_type(vehicle.vehicle_type) else {
            continue;
        };
        let country = vehicle
            .country
            .strip_prefix("country_")
            .unwrap_or(&vehicle.country);
        *counts.entry(format!("{unit_type}/{country}")).or_insert(0) += 1;
    }
    counts
}

fn showcase_unit_type(vehicle_type: &str) -> Option<&'static str> {
    Some(match vehicle_type {
        "Aircraft" => "aircraft",
        "Tank" => "tank",
        "Ship" => "ship",
        "Helicopter" => "helicopter",
        "Boat" => "boat",
        _ => return None,
    })
}

fn count_block(name: &str, counts: &BTreeMap<String, BTreeMap<String, i64>>) -> BlkBlock {
    let mut block = BlkBlock::new(name);
    for (unit_type, by_country) in counts {
        let mut entry = BlkBlock::new(unit_type.as_str());
        for (country, count) in by_country {
            set_int(&mut entry, country, *count as i32);
        }
        block.blocks.push(entry);
    }
    block
}

// ---------------------------------------------------------------------------------------
// Terse info for the user card
// ---------------------------------------------------------------------------------------

/// One block per requested user id: the account's nick, card and current showcase, or
/// `failed:b=yes` for an unknown account.
pub fn terse_info(
    uids: &[String],
    accounts: &crate::accounts::AccountStore,
    profiles: &crate::profiles::PlayerProfiles,
    tech_tree: &TechTree,
) -> crate::error::Result<BlkBlock> {
    let mut root = BlkBlock::new("");
    for uid in uids {
        let block = match accounts.by_user_id(uid) {
            Some(account) => {
                let profile = profiles.profile_of(uid)?;
                account_terse_info(uid, &account.nick, &profile, tech_tree)
            }
            None => {
                let mut block = BlkBlock::new(uid.as_str());
                set_param(&mut block, "failed", BlkValue::Bool(true));
                block
            }
        };
        root.blocks.push(block);
    }
    Ok(root)
}

fn account_terse_info(uid: &str, nick: &str, profile: &BlkBlock, tech_tree: &TechTree) -> BlkBlock {
    let looks = appearance(profile);
    let title = chosen_title(profile);
    let (showcase_type, showcase) = current_showcase_view(profile, tech_tree);
    let fields: [(&str, &str); 8] = [
        ("nick", nick),
        ("pilotIcon", looks.pilot_icon.as_deref().unwrap_or("")),
        ("title", &title),
        ("clanTag", ""),
        ("clanName", ""),
        ("background", looks.background.as_deref().unwrap_or("")),
        ("frame", looks.frame.as_deref().unwrap_or("")),
        ("shcType", &showcase_type),
    ];
    let mut block = BlkBlock::new(uid);
    for (name, value) in fields {
        set_string(&mut block, name, value);
    }
    block.blocks.push(showcase);
    block
}
