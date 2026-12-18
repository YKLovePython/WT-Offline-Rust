//! Crew skills, skill-point packs, Expert/Ace specialization and crew training fees.
//!
//! Ported from WT-Offline `apps/server/src/crew` (AGPL-3.0-or-later).

use std::collections::HashMap;

use wt_blk::BlkBlock;

use crate::datasets::{
    AceDiscountStage, CrewSkillData, CrewTrainingPrices, SkillFacts, SkillPointPack,
};
use crate::profile::{crew_of, CrewSlotAssignment};
use crate::profile_rules::{
    add_skill_points, can_afford, expert_to_ace_rp, is_trained_for, pay, set_skill_level,
    set_specialization, skill_level, skill_points, specialization_of, Price,
};
use crate::research::{Refusal, RuleOutcome};

const ACE: i32 = 2;

pub struct CrewSkillCatalogue {
    skills: HashMap<String, SkillFacts>,
    packs: HashMap<String, SkillPointPack>,
    pack_order: Vec<String>,
    training: HashMap<String, CrewTrainingPrices>,
    ace_discount_stages: Vec<AceDiscountStage>,
}

impl CrewSkillCatalogue {
    pub fn new(data: &CrewSkillData) -> Self {
        let mut skills = HashMap::new();
        for page in &data.pages {
            for skill in &page.skills {
                skills.insert(format!("{}/{}", page.name, skill.name), skill.clone());
            }
        }
        let mut packs = HashMap::new();
        let mut pack_order = Vec::new();
        for pack in &data.packs {
            if !packs.contains_key(&pack.name) {
                pack_order.push(pack.name.clone());
            }
            packs.insert(pack.name.clone(), pack.clone());
        }
        Self {
            skills,
            packs,
            pack_order,
            training: data
                .training
                .iter()
                .map(|prices| (prices.vehicle.clone(), prices.clone()))
                .collect(),
            ace_discount_stages: data.ace_discount_stages.clone(),
        }
    }

    pub fn skill(&self, page: &str, skill: &str) -> Option<&SkillFacts> {
        self.skills.get(&format!("{page}/{skill}"))
    }

    pub fn pack(&self, name: &str) -> Option<&SkillPointPack> {
        self.packs.get(name)
    }

    pub fn packs(&self) -> impl Iterator<Item = &SkillPointPack> {
        self.pack_order
            .iter()
            .filter_map(|name| self.packs.get(name))
    }

    pub fn training(&self, vehicle: &str) -> Option<&CrewTrainingPrices> {
        self.training.get(vehicle)
    }

    /// The golden eagle price of Ace for a vehicle, less the Expert-to-Ace discount stage the
    /// crew's progress has reached.
    pub fn ace_golden_eagles_price(&self, vehicle: &str, earned_ace_rp: i64) -> i64 {
        let Some(prices) = self.training.get(vehicle) else {
            return 0;
        };
        let base_gold = prices.ace_golden_eagles.max(0);
        let target_rp = prices.ace_research_points;
        if base_gold == 0 || target_rp <= 0 || earned_ace_rp <= 0 {
            return base_gold;
        }
        let progress_percent = earned_ace_rp * 100 / target_rp;
        let mut discount = 0;
        for stage in &self.ace_discount_stages {
            if progress_percent >= stage.percent && stage.discount > discount {
                discount = stage.discount;
            }
        }
        (base_gold - base_gold * discount / 100).max(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRaise {
    pub page: String,
    pub skill: String,
    pub levels: i64,
}

/// Crew training fee: putting a vehicle into a crew not trained for it yet costs the
/// vehicle's `trainCost` in silver lions.
pub fn training_fee(
    profile: &BlkBlock,
    catalogue: &CrewSkillCatalogue,
    assignments: &[CrewSlotAssignment],
) -> Price {
    let mut counted: Vec<(i32, &str)> = Vec::new();
    let mut silver_lions = 0;
    for assignment in assignments {
        if assignment.vehicle.is_empty() {
            continue;
        }
        let Some(crew) = crew_of(profile, assignment.crew_id) else {
            continue;
        };
        let key = (assignment.crew_id, assignment.vehicle.as_str());
        if is_trained_for(crew, &assignment.vehicle) || counted.contains(&key) {
            continue;
        }
        counted.push(key);
        silver_lions += catalogue
            .training(&assignment.vehicle)
            .map(|prices| prices.training)
            .unwrap_or(0);
    }
    Price {
        silver_lions,
        golden_eagles: 0,
    }
}

pub fn upgrade_crew_skills(
    profile: &mut BlkBlock,
    catalogue: &CrewSkillCatalogue,
    crew_id: i32,
    raises: &[SkillRaise],
) -> RuleOutcome {
    let mut cost = 0i64;
    let mut changes: Vec<(String, String, i64)> = Vec::new();
    // Validate everything first: a refused request must not touch the profile.
    {
        let Some(crew) = crew_of(profile, crew_id) else {
            return Err(Refusal::BadParams);
        };
        if raises.is_empty() {
            return Err(Refusal::BadParams);
        }
        for raise in raises {
            let Some(facts) = catalogue.skill(&raise.page, &raise.skill) else {
                return Err(Refusal::BadParams);
            };
            if raise.levels < 1 {
                return Err(Refusal::BadParams);
            }
            let current = skill_level(crew, &raise.page, &raise.skill);
            let level = current + raise.levels;
            if level > facts.level_costs.len() as i64 {
                return Err(Refusal::NotAvailable);
            }
            for next in (current + 1)..=level {
                cost += facts
                    .level_costs
                    .get((next - 1) as usize)
                    .copied()
                    .unwrap_or(0);
            }
            changes.push((raise.page.clone(), raise.skill.clone(), level));
        }
        if cost > skill_points(crew) {
            return Err(Refusal::NotEnoughSkillPoints);
        }
    }
    for (page, skill, level) in changes {
        let crew = crew_of_mut(profile, crew_id).expect("checked above");
        set_skill_level(crew, &page, &skill, level);
    }
    let crew = crew_of_mut(profile, crew_id).expect("checked above");
    add_skill_points(crew, -cost);
    Ok(())
}

pub fn buy_skill_points(
    profile: &mut BlkBlock,
    catalogue: &CrewSkillCatalogue,
    crew_id: i32,
    pack_name: &str,
) -> RuleOutcome {
    if crew_of(profile, crew_id).is_none() {
        return Err(Refusal::BadParams);
    }
    let Some(pack) = catalogue.pack(pack_name) else {
        return Err(Refusal::BadParams);
    };
    let price = Price {
        silver_lions: 0,
        golden_eagles: pack.golden_eagles,
    };
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    let crew = crew_of_mut(profile, crew_id).expect("checked above");
    add_skill_points(crew, pack.points);
    Ok(())
}

pub fn specialize_crew(
    profile: &mut BlkBlock,
    catalogue: &CrewSkillCatalogue,
    crew_id: i32,
    vehicle: &str,
) -> RuleOutcome {
    let Some(crew) = crew_of(profile, crew_id) else {
        return Err(Refusal::BadParams);
    };
    let Some(prices) = catalogue.training(vehicle) else {
        return Err(Refusal::BadParams);
    };
    if !is_trained_for(crew, vehicle) {
        return Err(Refusal::BadParams);
    }
    let spec = specialization_of(crew, vehicle);
    if spec >= ACE {
        return Err(Refusal::NotAvailable);
    }
    let price = if spec == 0 {
        Price {
            silver_lions: prices.expert,
            golden_eagles: 0,
        }
    } else {
        Price {
            silver_lions: 0,
            golden_eagles: catalogue
                .ace_golden_eagles_price(vehicle, expert_to_ace_rp(crew, vehicle)),
        }
    };
    if !can_afford(profile, price) {
        return Err(Refusal::NotEnoughMoney);
    }
    pay(profile, price);
    let crew = crew_of_mut(profile, crew_id).expect("checked above");
    set_specialization(crew, vehicle, spec + 1);
    Ok(())
}

fn crew_of_mut(profile: &mut BlkBlock, crew_id: i32) -> Option<&mut BlkBlock> {
    let name = format!("c{crew_id}");
    let crews = wt_blk::find_block_mut(profile, "crews")?;
    crews.blocks.iter_mut().find(|crew| crew.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datasets::{
        AceDiscountStage, CrewTrainingPrices, SkillFacts, SkillPage, SkillPointPack,
    };
    use crate::profile::{add_crew, put_vehicle_in_crew};

    fn catalogue() -> CrewSkillCatalogue {
        CrewSkillCatalogue::new(&CrewSkillData {
            pages: vec![SkillPage {
                name: "pilot".to_string(),
                page_type: "pilot".to_string(),
                skills: vec![SkillFacts {
                    name: "vitality".to_string(),
                    level_costs: vec![10, 20, 30],
                }],
            }],
            packs: vec![SkillPointPack {
                name: "pack_small".to_string(),
                golden_eagles: 100,
                points: 1_000,
            }],
            ace_discount_stages: vec![AceDiscountStage {
                percent: 50,
                discount: 20,
            }],
            training: vec![CrewTrainingPrices {
                vehicle: "v".to_string(),
                training: 1_000,
                expert: 500,
                ace_golden_eagles: 1_000,
                ace_research_points: 1_000,
            }],
        })
    }

    fn profile_with_crew() -> BlkBlock {
        let mut profile = BlkBlock::new("");
        let crew_id = add_crew(&mut profile, "country_usa");
        let crew = crew_of_mut(&mut profile, crew_id).unwrap();
        put_vehicle_in_crew(crew, "v");
        crate::profile::set_silver_lions(&mut profile, 5_000);
        crate::profile::set_golden_eagles(&mut profile, 2_000);
        profile
    }

    #[test]
    fn skill_upgrades_cost_points_from_the_catalogue() {
        let catalogue = catalogue();
        let mut profile = profile_with_crew();
        let crew = crew_of_mut(&mut profile, 0).unwrap();
        crate::profile_rules::add_skill_points(crew, 100);
        let raises = [SkillRaise {
            page: "pilot".to_string(),
            skill: "vitality".to_string(),
            levels: 2,
        }];
        assert_eq!(
            upgrade_crew_skills(&mut profile, &catalogue, 0, &raises),
            Ok(())
        );
        let crew = crate::profile::crew_of(&profile, 0).unwrap();
        assert_eq!(
            crate::profile_rules::skill_level(crew, "pilot", "vitality"),
            2
        );
        assert_eq!(crate::profile_rules::skill_points(crew), 70);
        let too_many = [SkillRaise {
            page: "pilot".to_string(),
            skill: "vitality".to_string(),
            levels: 2,
        }];
        assert_eq!(
            upgrade_crew_skills(&mut profile, &catalogue, 0, &too_many),
            Err(Refusal::NotAvailable)
        );
    }

    #[test]
    fn packs_and_specialization_use_money() {
        let catalogue = catalogue();
        let mut profile = profile_with_crew();
        assert_eq!(
            buy_skill_points(&mut profile, &catalogue, 0, "pack_small"),
            Ok(())
        );
        assert_eq!(crate::profile::golden_eagles(&profile), 1_900);
        assert_eq!(
            crate::profile_rules::skill_points(crate::profile::crew_of(&profile, 0).unwrap()),
            1_000
        );
        assert_eq!(specialize_crew(&mut profile, &catalogue, 0, "v"), Ok(()));
        assert_eq!(crate::profile::silver_lions(&profile), 4_500);
        assert_eq!(
            crate::profile_rules::specialization_of(
                crate::profile::crew_of(&profile, 0).unwrap(),
                "v"
            ),
            1
        );
        assert_eq!(catalogue.ace_golden_eagles_price("v", 600), 800);
        assert_eq!(catalogue.ace_golden_eagles_price("v", 100), 1_000);
        let crew = crew_of_mut(&mut profile, 0).unwrap();
        crate::profile_rules::add_expert_to_ace_rp(crew, "v", 600, 1_000);
        assert_eq!(specialize_crew(&mut profile, &catalogue, 0, "v"), Ok(()));
        assert_eq!(crate::profile::golden_eagles(&profile), 1_100);
        assert_eq!(
            specialize_crew(&mut profile, &catalogue, 0, "v"),
            Err(Refusal::NotAvailable)
        );
    }

    #[test]
    fn training_fee_counts_only_new_pairs() {
        let catalogue = catalogue();
        let profile = profile_with_crew();
        let fee = training_fee(
            &profile,
            &catalogue,
            &[CrewSlotAssignment {
                crew_id: 0,
                vehicle: "v".to_string(),
            }],
        );
        assert_eq!(fee.silver_lions, 0);
        let mut profile = profile;
        let crew = crew_of_mut(&mut profile, 0).unwrap();
        if let Some(aircrafts) = wt_blk::find_block_mut(crew, "aircrafts") {
            aircrafts.params.retain(|param| param.name != "trained");
        }
        let fee = training_fee(
            &profile,
            &catalogue,
            &[CrewSlotAssignment {
                crew_id: 0,
                vehicle: "v".to_string(),
            }],
        );
        assert_eq!(fee.silver_lions, 1_000);
    }
}
