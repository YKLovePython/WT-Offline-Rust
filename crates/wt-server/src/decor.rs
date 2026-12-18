//! Decorations for sale: skins, decals and attachables, from config/skins.blk,
//! config/decals.blk and config/attachable.blk, and the purchase rule.
//!
//! Ported from WT-Offline `apps/server/src/game-data/datasets/decor-catalogue.ts` and
//! `apps/server/src/decor/decor-purchase.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::BlkBlock;

use crate::error::Result;
use crate::game::{GameFiles, CHAR_PACK};
use crate::profile::{int_field, real_field};
use crate::profile_rules::{add_resource, can_afford, owns_resource, pay, Price};
use crate::research::{Refusal, RuleOutcome};

const SOURCES: [(&str, DecorKind, &str); 3] = [
    ("config/skins.blk", DecorKind::Skin, "skin"),
    ("config/decals.blk", DecorKind::Decal, "decal"),
    ("config/attachable.blk", DecorKind::Attachable, "attachable"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecorKind {
    Skin,
    Decal,
    Attachable,
}

impl DecorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DecorKind::Skin => "skin",
            DecorKind::Decal => "decal",
            DecorKind::Attachable => "attachable",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "skin" => Some(DecorKind::Skin),
            "decal" => Some(DecorKind::Decal),
            "attachable" => Some(DecorKind::Attachable),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecorPrice {
    pub kind: DecorKind,
    /// The client's key: `<vehicle>/<skin>` for skins, the name otherwise.
    pub key: String,
    pub silver_lions: i64,
    pub golden_eagles: i64,
}

fn price_of_number(block: &BlkBlock, name: &str) -> i64 {
    let value = real_field(block, name)
        .or_else(|| int_field(block, name).map(|value| value as f64))
        .unwrap_or(0.0);
    value.max(0.0) as i64
}

pub fn load_decor_catalogue(game: &GameFiles) -> Result<Vec<DecorPrice>> {
    let pack = game.pack(CHAR_PACK)?;
    let mut prices = Vec::new();
    for (path, kind, _) in SOURCES {
        let root = pack.read_blk(path)?;
        for entry in &root.blocks {
            let silver_lions = price_of_number(entry, "cost");
            let golden_eagles = price_of_number(entry, "costGold");
            if silver_lions > 0 || golden_eagles > 0 {
                prices.push(DecorPrice {
                    kind,
                    key: entry.name.to_string_lossy().into_owned(),
                    silver_lions,
                    golden_eagles,
                });
            }
        }
    }
    Ok(prices)
}

pub struct DecorShop {
    prices: HashMap<(DecorKind, String), DecorPrice>,
    order: Vec<(DecorKind, String)>,
}

impl DecorShop {
    pub fn new(prices: Vec<DecorPrice>) -> Self {
        let mut map = HashMap::new();
        let mut order = Vec::new();
        for price in prices {
            let key = (price.kind, price.key.clone());
            if !map.contains_key(&key) {
                order.push(key.clone());
            }
            map.insert(key, price);
        }
        Self { prices: map, order }
    }

    pub fn all(&self) -> Vec<&DecorPrice> {
        self.order
            .iter()
            .filter_map(|key| self.prices.get(key))
            .collect()
    }

    pub fn price(&self, kind: DecorKind, key: &str) -> Option<&DecorPrice> {
        self.prices.get(&(kind, key.to_string()))
    }
}

pub fn decor_key(kind: DecorKind, name: &str, vehicle: &str) -> String {
    if kind == DecorKind::Skin {
        format!("{vehicle}/{name}")
    } else {
        name.to_string()
    }
}

pub fn buy_decoration(
    profile: &mut BlkBlock,
    shop: &DecorShop,
    kind: DecorKind,
    key: &str,
    offered: Price,
) -> RuleOutcome {
    let Some(for_sale) = shop.price(kind, key) else {
        return Err(Refusal::NotAvailable);
    };
    if owns_resource(profile, key) {
        return Err(Refusal::NotAvailable);
    }
    let price = Price {
        silver_lions: for_sale.silver_lions,
        golden_eagles: for_sale.golden_eagles,
    };
    if price != offered {
        return Err(Refusal::PriceChanged);
    }
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    add_resource(profile, key, price);
    Ok(())
}
