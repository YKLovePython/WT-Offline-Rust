//! The unlock shop: purchasable unlocks (ship flags, profile icons and frames, awards).
//!
//! Ported from WT-Offline `apps/server/src/unlocks/unlock-purchase.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::BlkBlock;

use crate::datasets::UnlockPrice;
use crate::profile::{add_unlock, earned_unlocks};
use crate::profile_rules::{can_afford, pay, Price};
use crate::research::{Refusal, RuleOutcome};

pub struct UnlockShop {
    prices: HashMap<String, UnlockPrice>,
    order: Vec<String>,
}

impl UnlockShop {
    pub fn new(prices: Vec<UnlockPrice>) -> Self {
        let mut map: HashMap<String, UnlockPrice> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for price in prices {
            if !map.contains_key(&price.id) {
                order.push(price.id.clone());
            }
            map.insert(price.id.clone(), price);
        }
        Self { prices: map, order }
    }

    pub fn all(&self) -> Vec<&UnlockPrice> {
        self.order
            .iter()
            .filter_map(|id| self.prices.get(id))
            .collect()
    }

    pub fn price(&self, id: &str) -> Option<&UnlockPrice> {
        self.prices.get(id)
    }
}

pub fn buy_unlock(
    profile: &mut BlkBlock,
    shop: &UnlockShop,
    id: &str,
    offered: Price,
) -> RuleOutcome {
    let Some(for_sale) = shop.price(id) else {
        return Err(Refusal::NotAvailable);
    };
    if earned_unlocks(profile).iter().any(|earned| earned == id) {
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
    add_unlock(profile, id);
    Ok(())
}
