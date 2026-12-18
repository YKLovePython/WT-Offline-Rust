//! The one way services get a player's profile: the saved one, or a new one that is written
//! to the save before it is handed out.
//!
//! Every read and write is serialized, because several connection threads serve one player and
//! the client expects each answer to reflect the save. Derived state (research targets,
//! statuses, open ranks, earned unlocks, modification statuses) is brought up to date and
//! saved whenever a profile is handed out or changed. The starting content and the rules data
//! are read from the game files once, on first use.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use wt_blk::BlkBlock;

use crate::error::Result;
use crate::game::GameFiles;
use crate::game_data::{GameData, GameDataCache};
use crate::profile::{apply_starting_content, new_profile, StartingContent};
use crate::saves::SaveStore;

pub struct PlayerProfiles {
    saves: SaveStore,
    game: Arc<GameFiles>,
    data: Arc<GameDataCache>,
    starting_content: Mutex<Option<Arc<StartingContent>>>,
    lock: Mutex<()>,
}

impl PlayerProfiles {
    pub fn open(data_folder: &Path, game: Arc<GameFiles>, data: Arc<GameDataCache>) -> Self {
        Self {
            saves: SaveStore::new(data_folder),
            game,
            data,
            starting_content: Mutex::new(None),
            lock: Mutex::new(()),
        }
    }

    /// The saved profile, brought up to date and written back before it is returned. A new
    /// account gets Gaijin's template plus the starting content.
    pub fn profile_of(&self, user_id: &str) -> Result<BlkBlock> {
        let _guard = self.lock();
        let mut profile = self.load_or_create(user_id)?;
        self.refresh(&mut profile)?;
        self.saves.save_profile(user_id, &profile)?;
        Ok(profile)
    }

    /// Change the player's profile and write it to the save before returning it.
    pub fn update(&self, user_id: &str, change: impl FnOnce(&mut BlkBlock)) -> Result<BlkBlock> {
        Ok(self
            .update_when(user_id, |profile| {
                change(profile);
                true
            })?
            .expect("the change was accepted"))
    }

    /// Change the player's profile if `change` accepts (returns true); the change must not touch
    /// the profile when it refuses. Returns the saved profile, or `None` when refused.
    pub fn update_when(
        &self,
        user_id: &str,
        change: impl FnOnce(&mut BlkBlock) -> bool,
    ) -> Result<Option<BlkBlock>> {
        let _guard = self.lock();
        let loaded = self.saves.load_profile(user_id)?;
        let existed = loaded.is_some();
        let mut profile = match loaded {
            Some(profile) => profile,
            None => self.new_profile()?,
        };
        if !existed {
            // Bring a new profile's derived state up to date before the change, as the
            // upstream `updateWhen` does.
            self.refresh(&mut profile)?;
        }
        if !change(&mut profile) {
            if !existed {
                self.saves.save_profile(user_id, &profile)?;
            }
            return Ok(None);
        }
        self.refresh(&mut profile)?;
        self.saves.save_profile(user_id, &profile)?;
        Ok(Some(profile))
    }

    /// Read the account's profile and bring it up to date without saving a change request.
    pub fn refresh_profile(&self, user_id: &str) -> Result<BlkBlock> {
        self.profile_of(user_id)
    }

    fn load_or_create(&self, user_id: &str) -> Result<BlkBlock> {
        Ok(match self.saves.load_profile(user_id)? {
            Some(profile) => profile,
            None => self.new_profile()?,
        })
    }

    fn new_profile(&self) -> Result<BlkBlock> {
        let content = self.starting_content()?;
        Ok(new_profile(
            &self.game.new_account_template()?,
            content.as_ref(),
        ))
    }

    fn starting_content(&self) -> Result<Arc<StartingContent>> {
        let mut cached = self
            .starting_content
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(content) = cached.as_ref() {
            return Ok(content.clone());
        }
        let content = Arc::new(StartingContent::load(&self.game)?);
        *cached = Some(content.clone());
        Ok(content)
    }

    /// Bring the derived state of a profile up to date, in place.
    fn refresh(&self, profile: &mut BlkBlock) -> Result<()> {
        let content = self.starting_content()?;
        apply_starting_content(profile, &content);
        let data: Arc<GameData> = self.data.get()?;
        crate::research::refresh_research_state(profile, &data.rules());
        crate::modifications::refresh_module_state(profile, &data.equipment);
        let battle_data = self.data.battle_data()?;
        crate::battle::support_planes::grant_support_plane_modifications(
            profile,
            &battle_data.support_grants,
        );
        let now = crate::profile::server_time_now();
        crate::items::remove_expired_items(profile, now);
        crate::repair::repair_vehicles_over_time(profile, &data.repair, &data.tech_tree, now);
        crate::profile_rules::trim_user_logs(profile, 80);
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
