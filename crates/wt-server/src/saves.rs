//! Saves: one folder per account under `<data folder>/saves/<user id>/`.
//!
//!   save.json      format version and bookkeeping
//!   profile.blk    the profile, binary BLK with every value's type kept
//!
//! Every write reaches the disk before the caller answers the game; the profile is written
//! first and replaced atomically, so a crash never leaves a half-written save behind.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use wt_blk::{decode_blk, encode_blk, BlkBlock};

use crate::error::{Result, ServerError};
use crate::util::unix_time;

pub const SAVES_FOLDER: &str = "saves";
pub const SAVE_INFO_FILE: &str = "save.json";
pub const PROFILE_FILE: &str = "profile.blk";
/// Bump this and add an upgrade step when the save layout changes.
pub const CURRENT_FORMAT: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveInfo {
    format_version: u32,
    /// Unix time in seconds.
    created: String,
    updated: String,
}

pub struct SaveStore {
    folder: PathBuf,
}

impl SaveStore {
    pub fn new(data_folder: &Path) -> Self {
        Self {
            folder: data_folder.join(SAVES_FOLDER),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The account's profile, or `None` when the account has no save yet.
    pub fn load_profile(&self, user_id: &str) -> Result<Option<BlkBlock>> {
        let info_path = self.info_path(user_id)?;
        if !info_path.exists() {
            return Ok(None);
        }
        let info: SaveInfo = serde_json::from_str(&fs::read_to_string(&info_path)?)
            .map_err(|error| ServerError::Message(format!("{}: {error}", info_path.display())))?;
        if info.format_version != CURRENT_FORMAT {
            return Err(ServerError::Message(format!(
                "{}: save format version {} is not supported by this version (current: {})",
                info_path.display(),
                info.format_version,
                CURRENT_FORMAT
            )));
        }
        let profile_path = self.profile_path(user_id);
        let bytes = fs::read(&profile_path)?;
        decode_blk(&bytes, None)
            .map(Some)
            .map_err(|error| ServerError::Message(format!("{}: {error}", profile_path.display())))
    }

    pub fn save_profile(&self, user_id: &str, profile: &BlkBlock) -> Result<()> {
        let info_path = self.info_path(user_id)?;
        let created = if info_path.exists() {
            fs::read_to_string(&info_path)
                .ok()
                .and_then(|text| serde_json::from_str::<SaveInfo>(&text).ok())
                .map(|info| info.created)
                .unwrap_or_else(|| unix_time().to_string())
        } else {
            unix_time().to_string()
        };
        let profile_path = self.profile_path(user_id);
        if let Some(folder) = profile_path.parent() {
            fs::create_dir_all(folder)?;
        }
        let encoded = encode_blk(profile).map_err(|error| {
            ServerError::Message(format!("{}: {error}", profile_path.display()))
        })?;
        write_atomic(&profile_path, &encoded)?;
        let info = SaveInfo {
            format_version: CURRENT_FORMAT,
            created,
            updated: unix_time().to_string(),
        };
        write_atomic(&info_path, serde_json::to_string_pretty(&info)?.as_bytes())?;
        Ok(())
    }

    fn info_path(&self, user_id: &str) -> Result<PathBuf> {
        Ok(self.folder_of(user_id)?.join(SAVE_INFO_FILE))
    }

    fn profile_path(&self, user_id: &str) -> PathBuf {
        self.folder.join(user_id).join(PROFILE_FILE)
    }

    fn folder_of(&self, user_id: &str) -> Result<PathBuf> {
        if user_id.is_empty() || !user_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ServerError::Message(format!(
                "invalid user id for a save: {user_id}"
            )));
        }
        Ok(self.folder.join(user_id))
    }
}

pub(crate) fn write_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, content)?;
    if fs::rename(&temporary, path).is_err() {
        // Windows refuses to replace an existing file with rename.
        let _ = fs::remove_file(path);
        fs::rename(&temporary, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::set_param;

    #[test]
    fn a_save_round_trips_and_keeps_its_created_time() {
        let folder = tempfile::tempdir().unwrap();
        let store = SaveStore::new(folder.path());
        assert!(store.load_profile("100000001").unwrap().is_none());

        let mut profile = BlkBlock::new("");
        set_param(&mut profile, "nick", wt_blk::BlkValue::String("A".into()));
        store.save_profile("100000001", &profile).unwrap();
        let created = store.info_path("100000001").unwrap();
        let first = fs::read_to_string(&created).unwrap();

        let loaded = store.load_profile("100000001").unwrap().unwrap();
        assert_eq!(loaded, profile);
        store.save_profile("100000001", &loaded).unwrap();
        let info: SaveInfo = serde_json::from_str(&fs::read_to_string(&created).unwrap()).unwrap();
        let previous: SaveInfo = serde_json::from_str(&first).unwrap();
        assert_eq!(info.created, previous.created);
    }

    #[test]
    fn account_ids_must_be_numeric() {
        let folder = tempfile::tempdir().unwrap();
        let store = SaveStore::new(folder.path());
        assert!(store.load_profile("../../etc").is_err());
        assert!(store.save_profile("abc", &BlkBlock::new("")).is_err());
    }

    #[test]
    fn an_unknown_format_version_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let store = SaveStore::new(folder.path());
        let user = folder.path().join(SAVES_FOLDER).join("1");
        fs::create_dir_all(&user).unwrap();
        fs::write(
            user.join(SAVE_INFO_FILE),
            r#"{"formatVersion": 99, "created": "0", "updated": "0"}"#,
        )
        .unwrap();
        fs::write(user.join(PROFILE_FILE), [1u8]).unwrap();
        let error = store.load_profile("1").unwrap_err().to_string();
        assert!(error.contains("99"), "{error}");
    }
}
