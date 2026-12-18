//! All static game facts the rules layer needs, extracted once from the player's game packs
//! and cached for the lifetime of the server.

use std::sync::{Arc, Mutex};

use crate::crew::CrewSkillCatalogue;
use crate::datasets::{
    load_crew_skills, load_crew_slot_prices, load_era_requirements, load_multiplayer_missions,
    load_research_efficiency, load_research_points_per_golden_eagle, load_shop_countries,
    load_unlock_prices, load_vehicle_catalogue, load_vehicle_equipment, load_vehicle_repair,
    load_vehicle_unlocks, CrewSlotPrice, EraRequirements, ResearchEfficiencyData, UnlockDefinition,
};
use crate::decor::{load_decor_catalogue, DecorShop};
use crate::error::Result;
use crate::game::GameFiles;
use crate::game_modes::GameModes;
use crate::items::{load_item_definitions, ItemCatalogue, MAX_PIECES_PER_PURCHASE};
use crate::modifications::EquipmentCatalogue;
use crate::repair::RepairRules;
use crate::research::{ResearchRules, ResearchTuning, TechTree};
use crate::unlocks::UnlockShop;

pub struct GameData {
    pub tech_tree: TechTree,
    pub unlocks: UnlockShop,
    pub vehicle_unlocks: Vec<UnlockDefinition>,
    pub era_requirements: EraRequirements,
    pub crew_slot_prices: Vec<Option<CrewSlotPrice>>,
    pub research_points_per_golden_eagle: i64,
    pub crew_skills: CrewSkillCatalogue,
    pub equipment: EquipmentCatalogue,
    pub repair: RepairRules,
    pub items: ItemCatalogue,
    pub decor: DecorShop,
    pub research_efficiency: ResearchEfficiencyData,
    pub research_tuning: ResearchTuning,
}

impl GameData {
    pub fn load(game: &GameFiles) -> Result<Self> {
        let catalogue = load_vehicle_catalogue(game)?;
        let tech_tree = TechTree::new(&catalogue);
        let crew_skill_data = load_crew_skills(game)?;
        let equipment = EquipmentCatalogue::new(load_vehicle_equipment(game)?);
        let repair = RepairRules::new(&load_vehicle_repair(game)?);
        let items = ItemCatalogue::new(load_item_definitions(game)?, MAX_PIECES_PER_PURCHASE);
        let decor = DecorShop::new(load_decor_catalogue(game)?);
        let unlocks = UnlockShop::new(load_unlock_prices(game)?);
        Ok(Self {
            tech_tree,
            unlocks,
            vehicle_unlocks: load_vehicle_unlocks(game)?,
            era_requirements: load_era_requirements(game)?,
            crew_slot_prices: load_crew_slot_prices(game)?,
            research_points_per_golden_eagle: load_research_points_per_golden_eagle(game)?,
            crew_skills: CrewSkillCatalogue::new(&crew_skill_data),
            equipment,
            repair,
            items,
            decor,
            research_efficiency: load_research_efficiency(game)?,
            research_tuning: ResearchTuning::default(),
        })
    }

    pub fn rules(&self) -> ResearchRules<'_> {
        ResearchRules {
            tech_tree: &self.tech_tree,
            era_requirements: &self.era_requirements,
            vehicle_unlocks: &self.vehicle_unlocks,
            crew_slot_prices: &self.crew_slot_prices,
            research_points_per_golden_eagle: self.research_points_per_golden_eagle,
            tuning: self.research_tuning,
        }
    }
}

/// Reads the game facts on first use and keeps them; a failure is reported every time until
/// the game folder is fixed, instead of caching the error.
pub struct GameDataCache {
    game: Arc<GameFiles>,
    loaded: Mutex<Option<Arc<GameData>>>,
    game_modes: Mutex<Option<Arc<GameModes>>>,
}

impl GameDataCache {
    pub fn new(game: Arc<GameFiles>) -> Self {
        Self {
            game,
            loaded: Mutex::new(None),
            game_modes: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Result<Arc<GameData>> {
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(data) = loaded.as_ref() {
            return Ok(data.clone());
        }
        let data = Arc::new(GameData::load(&self.game)?);
        *loaded = Some(data.clone());
        Ok(data)
    }

    /// The game modes are loaded separately, on the first matching request: they read every
    /// multiplayer mission file of `mis.vromfs.bin`, which the char service does not need.
    pub fn game_modes(&self) -> Result<Arc<GameModes>> {
        let mut loaded = self
            .game_modes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(modes) = loaded.as_ref() {
            return Ok(modes.clone());
        }
        let missions = load_multiplayer_missions(&self.game)?;
        let countries = load_shop_countries(&self.game)?;
        let modes = Arc::new(GameModes::new(&missions, countries, 17, &mut |_line| {}));
        *loaded = Some(modes.clone());
        Ok(modes)
    }
}
