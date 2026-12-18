//! Classic items: the definitions in config/items.blk, the catalogue, and the rules for
//! buying, granting, activating and expiring them.
//!
//! Ported from WT-Offline `apps/server/src/game-data/datasets/item-catalogue.ts`,
//! `apps/server/src/items/*` and `apps/server/src/profile/profile-items.ts`
//! (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::{find_block, find_param, set_param, BlkBlock, BlkParam, BlkValue};

use crate::error::Result;
use crate::game::{GameFiles, CHAR_PACK};
use crate::profile::{bool_field, hours_to_ticks, server_time_from_unix_ms, string_field};
use crate::profile_rules::{
    activate, active_uids, add_item, can_afford, item_record, item_record_mut, owned_item,
    owned_items, pay, remove_item, set_item_count, set_item_expiry, NewItem, Price,
};
use crate::research::{Refusal, RuleOutcome, TechTree};

pub const ITEMS_PATH: &str = "config/items.blk";

/// Item types the client's item storage knows; other blocks of items.blk are skipped.
pub const KNOWN_ITEM_TYPES: [&str; 5] = [
    "rateBooster",
    "personalDiscounts",
    "wager",
    "missionOrder",
    "universalSpare",
];

/// The most pieces one `cln_buy_item` may ask for (upstream `tuning/limits.jsonc`).
pub const MAX_PIECES_PER_PURCHASE: i64 = 1000;

// ---------------------------------------------------------------------------------------
// Definitions
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareConditions {
    pub spares: i64,
    /// Empty: any country.
    pub countries: Vec<String>,
    /// The client's lower-case unit type names; empty: any.
    pub unit_types: Vec<String>,
    pub min_rank: Option<i64>,
    pub max_rank: Option<i64>,
}

/// An unlock mode block: its type and the raw block so later rules can read its conditions.
#[derive(Debug, Clone, PartialEq)]
pub struct StreakMode {
    pub mode_type: String,
    pub raw: BlkBlock,
}

impl StreakMode {
    pub fn of(block: &BlkBlock) -> Self {
        Self {
            mode_type: string_field(block, "type").unwrap_or("").to_string(),
            raw: block.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoosterStop {
    pub stop_type: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoosterDefinition {
    pub wp_percent: i64,
    pub rp_percent: i64,
    /// False for the "(all allies)" boosters.
    pub personal: bool,
    /// `spentInSessionTimeMin`; 0 when a battle counts once however long it lasts.
    pub minutes_per_battle: i64,
    pub event: Option<StreakMode>,
    pub stop: BoosterStop,
}

pub type WagerRewardTerms = [f64; 3];

#[derive(Debug, Clone, PartialEq)]
pub struct WagerReward {
    pub stage: i64,
    pub rp: Option<WagerRewardTerms>,
    pub free_rp: Option<WagerRewardTerms>,
    pub wp: Option<WagerRewardTerms>,
    pub gold: Option<WagerRewardTerms>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WagerDefinition {
    pub min_stake: i64,
    pub max_stake: i64,
    pub stake_step: i64,
    pub golden_eagles: bool,
    pub max_wins: i64,
    pub max_fails: i64,
    pub win: Option<StreakMode>,
    pub active: Option<StreakMode>,
    /// Sorted by stage.
    pub rewards: Vec<WagerReward>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscountCategory {
    pub name: String,
    pub keys: HashMap<String, i64>,
    pub vehicles: HashMap<String, i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscountDefinition {
    pub max_purchases: i64,
    pub categories: Vec<DiscountCategory>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDefinition {
    pub name: String,
    pub item_type: String,
    pub silver_lions: i64,
    pub golden_eagles: i64,
    pub pieces_per_purchase: i64,
    pub purchase_feature: Option<String>,
    pub lifetime_hours: Option<f64>,
    pub lifetime_hours_after_activation: Option<f64>,
    /// Unix milliseconds.
    pub expires_at: Option<i64>,
    pub stacks: bool,
    pub spare: Option<SpareConditions>,
    pub booster: Option<BoosterDefinition>,
    pub wager: Option<WagerDefinition>,
    pub discount: Option<DiscountDefinition>,
    pub recycle_item_result: Option<i64>,
}

fn string_list(block: &BlkBlock, name: &str) -> Vec<String> {
    block
        .params
        .iter()
        .filter(|param| param.name == name)
        .filter_map(|param| match &param.value {
            BlkValue::String(value) => value.as_str().map(str::to_string),
            _ => None,
        })
        .collect()
}

fn number(block: &BlkBlock, name: &str) -> Option<f64> {
    match find_param(block, name)?.value.clone() {
        BlkValue::Int(value) => Some(f64::from(value)),
        BlkValue::Real(value) => Some(f64::from(value)),
        _ => None,
    }
}

fn nested<'a>(block: &'a BlkBlock, name: &str) -> Option<&'a BlkBlock> {
    find_block(block, name)
}

pub fn load_item_definitions(game: &GameFiles) -> Result<Vec<ItemDefinition>> {
    let pack = game.pack(CHAR_PACK)?;
    let root = pack.read_blk(ITEMS_PATH)?;
    Ok(root.blocks.iter().flat_map(item_of).collect())
}

fn item_of(entry: &BlkBlock) -> Vec<ItemDefinition> {
    let Some(item_type) = string_field(entry, "type") else {
        return Vec::new();
    };
    let lifetime_hours = positive(number(entry, "expiredTimeH"));
    let lifetime_hours_after_activation = positive(number(entry, "expiredTimeHAfterActivation"));
    let expires_at = utc_time(string_field(entry, "expiredAt"));
    let purchase_feature = string_field(entry, "purchase_feature")
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let recycle_item_result = positive(number(entry, "recycleItemResult")).map(|v| v as i64);
    let spare = nested(entry, "universalSpareParams").map(spare_of);
    let booster = nested(entry, "rateBoosterParams").map(booster_of);
    let wager = nested(entry, "wagerParams").map(wager_of);
    let discount = nested(entry, "personalDiscountsParams").map(discount_of);
    vec![ItemDefinition {
        name: entry.name.to_string_lossy().into_owned(),
        item_type: item_type.to_string(),
        silver_lions: number(entry, "cost").unwrap_or(0.0).max(0.0) as i64,
        golden_eagles: number(entry, "costGold").unwrap_or(0.0).max(0.0) as i64,
        pieces_per_purchase: number(entry, "sell_count_step").unwrap_or(1.0).max(1.0) as i64,
        purchase_feature,
        lifetime_hours,
        lifetime_hours_after_activation,
        expires_at,
        stacks: bool_field(entry, "canPacked").unwrap_or(false),
        spare,
        booster,
        wager,
        discount,
        recycle_item_result,
    }]
}

fn spare_of(params: &BlkBlock) -> SpareConditions {
    SpareConditions {
        spares: number(params, "numSpares").unwrap_or(1.0).max(1.0) as i64,
        countries: string_list(params, "country"),
        unit_types: string_list(params, "unitType"),
        min_rank: number(params, "minRank").map(|value| value as i64),
        max_rank: number(params, "maxRank").map(|value| value as i64),
    }
}

fn booster_of(params: &BlkBlock) -> BoosterDefinition {
    let event = nested(params, "event").map(StreakMode::of);
    let stop = nested(params, "stop");
    BoosterDefinition {
        wp_percent: number(params, "wpRate").unwrap_or(0.0).max(0.0) as i64,
        rp_percent: number(params, "xpRate").unwrap_or(0.0).max(0.0) as i64,
        personal: bool_field(params, "personal").unwrap_or(true),
        minutes_per_battle: number(params, "spentInSessionTimeMin")
            .unwrap_or(0.0)
            .max(0.0) as i64,
        event,
        stop: BoosterStop {
            stop_type: stop
                .and_then(|stop| string_field(stop, "type"))
                .unwrap_or("sessionsStarted")
                .to_string(),
            count: stop
                .and_then(|stop| number(stop, "num"))
                .unwrap_or(1.0)
                .max(1.0) as i64,
        },
    }
}

fn wager_of(params: &BlkBlock) -> WagerDefinition {
    let win = nested(params, "win").map(StreakMode::of);
    let active = nested(params, "active").map(StreakMode::of);
    let mut rewards: Vec<WagerReward> = nested(params, "winParams")
        .map(|win_params| {
            win_params
                .blocks
                .iter()
                .filter(|block| block.name == "reward")
                .filter_map(|reward| {
                    let stage = number(reward, "param").unwrap_or(0.0) as i64;
                    let terms = |name: &str| -> Option<WagerRewardTerms> {
                        match find_param(reward, name).map(|param| &param.value) {
                            Some(BlkValue::Point3(value))
                                if value.iter().any(|part| *part != 0.0) =>
                            {
                                Some([
                                    f64::from(value[0]),
                                    f64::from(value[1]),
                                    f64::from(value[2]),
                                ])
                            }
                            _ => None,
                        }
                    };
                    let rp = terms("rpRewardParams");
                    let free_rp = terms("freeRpRewardParams");
                    let wp = terms("wpRewardParams");
                    let gold = terms("goldRewardParams");
                    let any = rp.is_some() || free_rp.is_some() || wp.is_some() || gold.is_some();
                    (stage > 0 && any).then_some(WagerReward {
                        stage,
                        rp,
                        free_rp,
                        wp,
                        gold,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    rewards.sort_by_key(|reward| reward.stage);
    WagerDefinition {
        min_stake: number(params, "minWager").unwrap_or(0.0).max(0.0) as i64,
        max_stake: number(params, "maxWager").unwrap_or(0.0).max(0.0) as i64,
        stake_step: number(params, "wagerStep").unwrap_or(1.0).max(1.0) as i64,
        golden_eagles: bool_field(params, "goldWager").unwrap_or(false),
        max_wins: number(params, "maxWins").unwrap_or(0.0).max(0.0) as i64,
        max_fails: number(params, "maxFails").unwrap_or(0.0).max(0.0) as i64,
        win,
        active,
        rewards,
    }
}

fn discount_of(params: &BlkBlock) -> DiscountDefinition {
    let description = nested(params, "discountsDesc");
    DiscountDefinition {
        max_purchases: number(params, "purchasesMaxCount").unwrap_or(0.0) as i64,
        categories: description
            .map(|description| {
                description
                    .blocks
                    .iter()
                    .map(|category| DiscountCategory {
                        name: category.name.to_string_lossy().into_owned(),
                        keys: ints_of(category),
                        vehicles: nested(category, "aircrafts")
                            .map(ints_of)
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn ints_of(block: &BlkBlock) -> HashMap<String, i64> {
    block
        .params
        .iter()
        .filter_map(|param| match &param.value {
            BlkValue::Int(value) => {
                Some((param.name.to_string_lossy().into_owned(), i64::from(*value)))
            }
            _ => None,
        })
        .collect()
}

fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|value| *value > 0.0)
}

/// "YYYY-MM-DD hh:mm:ss" in UTC (also with a T separator), as Unix milliseconds.
fn utc_time(text: Option<&str>) -> Option<i64> {
    let text = text?.trim();
    let bytes = text.as_bytes();
    if bytes.len() != 19 {
        return None;
    }
    let separator = bytes[10];
    if !(separator == b' ' || separator == b'T')
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = &text[range];
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let year = number(0..4)?;
    let month = number(5..7)?;
    let day = number(8..10)?;
    let hour = number(11..13)?;
    let minute = number(14..16)?;
    let second = number(17..19)?;
    let days = days_from_civil(year, month, day);
    Some((days * 86_400 + hour * 3_600 + minute * 60 + second) * 1_000)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

// ---------------------------------------------------------------------------------------
// The catalogue
// ---------------------------------------------------------------------------------------

pub struct ItemCatalogue {
    items: HashMap<String, ItemDefinition>,
    order: Vec<String>,
    pub max_pieces_per_purchase: i64,
}

impl ItemCatalogue {
    pub fn new(definitions: Vec<ItemDefinition>, max_pieces_per_purchase: i64) -> Self {
        let mut items = HashMap::new();
        let mut order = Vec::new();
        for definition in definitions {
            if !KNOWN_ITEM_TYPES.contains(&definition.item_type.as_str()) {
                continue;
            }
            if !items.contains_key(&definition.name) {
                order.push(definition.name.clone());
                items.insert(definition.name.clone(), definition);
            }
        }
        Self {
            items,
            order,
            max_pieces_per_purchase,
        }
    }

    pub fn item(&self, name: &str) -> Option<&ItemDefinition> {
        self.items.get(name)
    }

    /// Items the shop sells, with their price per piece.
    pub fn for_sale(&self) -> Vec<&ItemDefinition> {
        self.order
            .iter()
            .filter_map(|name| self.items.get(name))
            .filter(|item| is_for_sale(item))
            .collect()
    }
}

pub fn is_for_sale(item: &ItemDefinition) -> bool {
    item.purchase_feature.is_none() && (item.silver_lions > 0 || item.golden_eagles > 0)
}

// ---------------------------------------------------------------------------------------
// Granting, buying and activating items
// ---------------------------------------------------------------------------------------

/// When an item given now expires, or `None` for never.
pub fn expiry_of(item: &ItemDefinition, now: i64) -> Option<i64> {
    let from_lifetime = item.lifetime_hours.map(|hours| now + hours_to_ticks(hours));
    let fixed = item.expires_at.map(server_time_from_unix_ms);
    match (from_lifetime, fixed) {
        (None, None) => None,
        (Some(lifetime), None) => Some(lifetime),
        (None, Some(fixed)) => Some(fixed),
        (Some(lifetime), Some(fixed)) => Some(fixed.min(lifetime)),
    }
}

fn new_item(item: &ItemDefinition, count: i64, now: i64) -> NewItem {
    let (params, blocks) = type_fields(item);
    NewItem {
        id: item.name.clone(),
        item_type: item.item_type.clone(),
        count,
        expires_at: expiry_of(item, now),
        params,
        blocks,
    }
}

fn type_fields(item: &ItemDefinition) -> (Vec<BlkParam>, Vec<BlkBlock>) {
    if item.item_type == "wager" {
        return (
            vec![
                int_param("numWins", 0),
                int_param("numBattles", 0),
                int_param("wager", 0),
            ],
            Vec::new(),
        );
    }
    if item.item_type == "personalDiscounts" {
        if let Some(discount) = &item.discount {
            return (
                vec![
                    int_param("purchasesCount", 0),
                    int_param("purchasesMaxCount", discount.max_purchases),
                ],
                vec![discount_description(discount)],
            );
        }
    }
    (Vec::new(), Vec::new())
}

fn discount_description(discount: &DiscountDefinition) -> BlkBlock {
    let mut description = BlkBlock::new("discountsDesc");
    for category in &discount.categories {
        let mut block = BlkBlock::new(category.name.as_str());
        for (key, percent) in &category.keys {
            block.params.push(int_param(key, *percent));
        }
        if !category.vehicles.is_empty() {
            let mut aircrafts = BlkBlock::new("aircrafts");
            for (vehicle, percent) in &category.vehicles {
                aircrafts.params.push(int_param(vehicle, *percent));
            }
            block.blocks.push(aircrafts);
        }
        description.blocks.push(block);
    }
    description
}

fn int_param(name: &str, value: i64) -> BlkParam {
    BlkParam::new(name, BlkValue::Int(value as i32))
}

pub fn grant_item(profile: &mut BlkBlock, item: &ItemDefinition, pieces: i64, now: i64) {
    if item.stacks {
        let stack = owned_items(profile)
            .into_iter()
            .find(|owned| owned.id == item.name);
        if let Some(stack) = stack {
            set_item_count(profile, &stack.uid, stack.count + pieces);
            return;
        }
        add_item(profile, new_item(item, pieces, now), now);
        return;
    }
    for _ in 0..pieces {
        add_item(profile, new_item(item, 1, now), now);
    }
}

pub fn buy_item(
    profile: &mut BlkBlock,
    catalogue: &ItemCatalogue,
    name: &str,
    pieces: i64,
    offered: Price,
    now: i64,
) -> RuleOutcome {
    let Some(item) = catalogue.item(name) else {
        return Err(Refusal::BadParams);
    };
    if pieces < 1 || pieces > catalogue.max_pieces_per_purchase {
        return Err(Refusal::BadParams);
    }
    if !is_for_sale(item) {
        return Err(Refusal::NotAvailable);
    }
    let price = Price {
        silver_lions: item.silver_lions * pieces,
        golden_eagles: item.golden_eagles * pieces,
    };
    if price.silver_lions != offered.silver_lions || price.golden_eagles != offered.golden_eagles {
        return Err(Refusal::PriceChanged);
    }
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    grant_item(profile, item, pieces, now);
    Ok(())
}

pub fn activate_booster(profile: &mut BlkBlock, uid: &str) -> RuleOutcome {
    let Some(owned) = owned_item(profile, uid) else {
        return Err(Refusal::BadParams);
    };
    if owned.item_type != "rateBooster" || owned.count < 1 {
        return Err(Refusal::BadParams);
    }
    if active_uids(profile, "itemActiveBoosters")
        .iter()
        .any(|active| active == uid)
    {
        return Err(Refusal::NotAvailable);
    }
    activate(profile, "itemActiveBoosters", uid);
    Ok(())
}

pub fn activate_discount(
    profile: &mut BlkBlock,
    catalogue: &ItemCatalogue,
    uid: &str,
    now: i64,
) -> RuleOutcome {
    let Some(owned) = owned_item(profile, uid) else {
        return Err(Refusal::BadParams);
    };
    let Some(item) = catalogue.item(&owned.id) else {
        return Err(Refusal::BadParams);
    };
    if owned.item_type != "personalDiscounts" {
        return Err(Refusal::BadParams);
    }
    if active_uids(profile, "itemActiveDiscounts")
        .iter()
        .any(|active| active == uid)
    {
        return Err(Refusal::NotAvailable);
    }
    if let Some(hours) = item.lifetime_hours_after_activation {
        let end = now + hours_to_ticks(hours);
        if owned.expires_at.is_none_or(|expires| end < expires) {
            set_item_expiry(profile, uid, end);
        }
    }
    activate(profile, "itemActiveDiscounts", uid);
    Ok(())
}

pub fn start_wager(
    profile: &mut BlkBlock,
    catalogue: &ItemCatalogue,
    uid: &str,
    stake: i64,
) -> RuleOutcome {
    let Some(owned) = owned_item(profile, uid) else {
        return Err(Refusal::BadParams);
    };
    let Some(limits) = catalogue
        .item(&owned.id)
        .and_then(|item| item.wager.as_ref())
    else {
        return Err(Refusal::BadParams);
    };
    if item_record(profile, uid).is_none() || owned.item_type != "wager" {
        return Err(Refusal::BadParams);
    }
    let current = active_uids(profile, "itemActiveWagers");
    if current.iter().any(|active| active == uid) {
        return Err(Refusal::NotAvailable);
    }
    if !is_offered_stake(stake, limits.min_stake, limits.max_stake, limits.stake_step) {
        return Err(Refusal::BadParams);
    }
    let price = if limits.golden_eagles {
        Price {
            silver_lions: 0,
            golden_eagles: stake,
        }
    } else {
        Price {
            silver_lions: stake,
            golden_eagles: 0,
        }
    };
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    for replaced in current {
        remove_item(profile, &replaced);
    }
    if let Some(record) = item_record_mut(profile, uid) {
        set_param(record, "wager", BlkValue::Int(stake as i32));
        set_param(record, "numWins", BlkValue::Int(0));
        set_param(record, "numBattles", BlkValue::Int(0));
    }
    activate(profile, "itemActiveWagers", uid);
    Ok(())
}

fn is_offered_stake(stake: i64, min: i64, max: i64, step: i64) -> bool {
    if max == 0 || max == min {
        return stake == min;
    }
    stake >= min && stake <= max && ((stake - min) % step.max(1) == 0 || stake == max)
}

const UNIT_TYPE_NAME: [(&str, &str); 5] = [
    ("Aircraft", "aircraft"),
    ("Tank", "tank"),
    ("Ship", "ship"),
    ("Helicopter", "helicopter"),
    ("Boat", "boat"),
];

pub fn apply_universal_spares(
    profile: &mut BlkBlock,
    catalogue: &ItemCatalogue,
    tech_tree: &TechTree,
    uid: &str,
    vehicle_name: &str,
    pieces: i64,
) -> RuleOutcome {
    let Some(owned) = owned_item(profile, uid) else {
        return Err(Refusal::BadParams);
    };
    let Some(conditions) = catalogue
        .item(&owned.id)
        .and_then(|item| item.spare.as_ref())
    else {
        return Err(Refusal::BadParams);
    };
    let Some(vehicle) = tech_tree.vehicle(vehicle_name) else {
        return Err(Refusal::BadParams);
    };
    if owned.item_type != "universalSpare" {
        return Err(Refusal::BadParams);
    }
    if pieces < 1 || pieces > owned.count {
        return Err(Refusal::BadParams);
    }
    if !crate::profile::owns_vehicle(profile, &vehicle.name) || !fits(vehicle, conditions) {
        return Err(Refusal::NotAvailable);
    }
    let current = crate::profile_rules::vehicle_spare_count(profile, &vehicle.name);
    let spares = current + conditions.spares * pieces;
    if spares > crate::modifications::MAX_SPARE_AMOUNT {
        return Err(Refusal::NotAvailable);
    }
    crate::profile_rules::set_vehicle_spare_count(profile, &vehicle.name, spares);
    if owned.count == pieces {
        remove_item(profile, uid);
    } else {
        set_item_count(profile, uid, owned.count - pieces);
    }
    Ok(())
}

fn fits(vehicle: &crate::research::TreeVehicle, conditions: &SpareConditions) -> bool {
    if !conditions.countries.is_empty() && !conditions.countries.contains(&vehicle.country) {
        return false;
    }
    if conditions
        .min_rank
        .is_some_and(|min| i64::from(vehicle.rank) < min)
    {
        return false;
    }
    if conditions
        .max_rank
        .is_some_and(|max| i64::from(vehicle.rank) > max)
    {
        return false;
    }
    if conditions.unit_types.is_empty() {
        return true;
    }
    UNIT_TYPE_NAME
        .iter()
        .find(|(vehicle_type, _)| *vehicle_type == vehicle.vehicle_type)
        .is_some_and(|(_, name)| conditions.unit_types.iter().any(|kind| kind == name))
}

/// Remove classic items whose time is up, together with their active-list entries.
pub fn remove_expired_items(profile: &mut BlkBlock, now: i64) {
    let expired: Vec<String> = owned_items(profile)
        .into_iter()
        .filter(|item| item.expires_at.is_some_and(|expires| expires <= now))
        .map(|item| item.uid)
        .collect();
    for uid in expired {
        remove_item(profile, &uid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::server_time_now;

    fn item(name: &str, item_type: &str, silver: i64, gold: i64) -> ItemDefinition {
        ItemDefinition {
            name: name.to_string(),
            item_type: item_type.to_string(),
            silver_lions: silver,
            golden_eagles: gold,
            pieces_per_purchase: 1,
            purchase_feature: None,
            lifetime_hours: Some(24.0),
            lifetime_hours_after_activation: None,
            expires_at: None,
            stacks: false,
            spare: None,
            booster: None,
            wager: None,
            discount: None,
            recycle_item_result: None,
        }
    }

    #[test]
    fn buying_an_item_charges_per_piece_and_grants_separate_uids() {
        let catalogue = ItemCatalogue::new(vec![item("booster", "rateBooster", 100, 0)], 10);
        let mut profile = BlkBlock::new("");
        crate::profile::set_silver_lions(&mut profile, 1000);
        let now = server_time_now();
        let offered = Price {
            silver_lions: 300,
            golden_eagles: 0,
        };
        assert_eq!(
            buy_item(&mut profile, &catalogue, "booster", 3, offered, now),
            Ok(())
        );
        assert_eq!(crate::profile::silver_lions(&profile), 700);
        let owned = owned_items(&profile);
        assert_eq!(owned.len(), 3);
        assert!(owned.iter().all(|item| item.count == 1));
        assert!(owned.iter().all(|item| item.expires_at.is_some()));
        let wrong = Price {
            silver_lions: 100,
            golden_eagles: 0,
        };
        assert_eq!(
            buy_item(&mut profile, &catalogue, "booster", 3, wrong, now),
            Err(Refusal::PriceChanged)
        );
    }

    #[test]
    fn stacking_items_grow_one_record() {
        let mut stacked = item("spare", "universalSpare", 50, 0);
        stacked.stacks = true;
        let catalogue = ItemCatalogue::new(vec![stacked], 10);
        let mut profile = BlkBlock::new("");
        crate::profile::set_silver_lions(&mut profile, 1000);
        let now = server_time_now();
        for _ in 0..2 {
            assert_eq!(
                buy_item(
                    &mut profile,
                    &catalogue,
                    "spare",
                    2,
                    Price {
                        silver_lions: 100,
                        golden_eagles: 0
                    },
                    now
                ),
                Ok(())
            );
        }
        let owned = owned_items(&profile);
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].count, 4);
    }

    #[test]
    fn boosters_and_expiry_work() {
        let catalogue = ItemCatalogue::new(vec![item("booster", "rateBooster", 100, 0)], 10);
        let mut profile = BlkBlock::new("");
        crate::profile::set_silver_lions(&mut profile, 1000);
        let now = server_time_now();
        buy_item(
            &mut profile,
            &catalogue,
            "booster",
            1,
            Price {
                silver_lions: 100,
                golden_eagles: 0,
            },
            now,
        )
        .unwrap();
        let uid = owned_items(&profile)[0].uid.clone();
        assert_eq!(activate_booster(&mut profile, &uid), Ok(()));
        assert_eq!(
            activate_booster(&mut profile, &uid),
            Err(Refusal::NotAvailable)
        );
        remove_expired_items(&mut profile, now + crate::profile::TICKS_PER_HOUR * 25);
        assert!(owned_items(&profile).is_empty());
        assert!(active_uids(&profile, "itemActiveBoosters").is_empty());
    }

    #[test]
    fn timestamps_parse_as_utc() {
        assert_eq!(utc_time(Some("1970-01-01 00:00:00")), Some(0));
        assert_eq!(
            utc_time(Some("2024-03-01T12:30:00")),
            Some(1_709_296_200_000)
        );
        assert_eq!(utc_time(Some("bad")), None);
    }

    #[test]
    fn the_real_pack_gives_items() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let game = GameFiles::new(Some(folder.into()));
        let definitions = load_item_definitions(&game).unwrap();
        let catalogue = ItemCatalogue::new(definitions, MAX_PIECES_PER_PURCHASE);
        assert!(!catalogue.for_sale().is_empty());
    }
}
