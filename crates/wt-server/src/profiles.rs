//! The one way services get a player's profile: the saved one, or a new one that is written
//! to the save before it is handed out.
//!
//! Every read and write is serialized, because several connection threads serve one player and
//! the client expects each answer to reflect the save. The starting content is read from the
//! game files once, on the first new profile.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use wt_blk::BlkBlock;

use crate::error::Result;
use crate::game::GameFiles;
use crate::profile::{apply_starting_content, new_profile, StartingContent};
use crate::saves::SaveStore;

pub struct PlayerProfiles {
    saves: SaveStore,
    game: Arc<GameFiles>,
    starting_content: Mutex<Option<Arc<StartingContent>>>,
    lock: Mutex<()>,
}

impl PlayerProfiles {
    pub fn open(data_folder: &Path, game: Arc<GameFiles>) -> Self {
        Self {
            saves: SaveStore::new(data_folder),
            game,
            starting_content: Mutex::new(None),
            lock: Mutex::new(()),
        }
    }

    /// The saved profile, brought up to date and written back before it is returned. A new
    /// account gets Gaijin's template plus the starting content.
    pub fn profile_of(&self, user_id: &str) -> Result<BlkBlock> {
        let _guard = self.lock();
        let mut profile = self.load_or_create(user_id)?;
        let content = self.starting_content()?;
        apply_starting_content(&mut profile, &content);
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
        let starting_content = self.starting_content()?;
        let mut profile = match loaded {
            Some(profile) => profile,
            None => new_profile(&self.game.new_account_template()?, &starting_content),
        };
        apply_starting_content(&mut profile, &starting_content);
        if !change(&mut profile) {
            if !existed {
                self.saves.save_profile(user_id, &profile)?;
            }
            return Ok(None);
        }
        self.saves.save_profile(user_id, &profile)?;
        Ok(Some(profile))
    }

    fn load_or_create(&self, user_id: &str) -> Result<BlkBlock> {
        Ok(match self.saves.load_profile(user_id)? {
            Some(profile) => profile,
            None => {
                let content = self.starting_content()?;
                new_profile(&self.game.new_account_template()?, &content)
            }
        })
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

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
