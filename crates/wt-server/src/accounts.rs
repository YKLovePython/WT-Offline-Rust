//! Local accounts behind the login service, kept in `<data folder>/accounts.json`.
//!
//! Accounts are created through explicit registration; sign-in verifies the credentials of an
//! existing account. Sign-in is matched without regard to the case of the login.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::error::{Result, ServerError};
use crate::password::{hash_password, verify_password};
use crate::util::unix_time;

pub const ACCOUNT_FILE: &str = "accounts.json";
const FIRST_USER_ID: u64 = 100_000_001;
const NICK_MAX_CHARS: usize = 16;
const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// What the player types into the login window; matched without regard to case.
    pub login: String,
    /// Decimal user id, as the login and char services exchange it.
    pub user_id: String,
    pub nick: String,
    pub password_hash: String,
    /// Unix time in seconds.
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInResult {
    SignedIn(Account),
    UnknownLogin,
    WrongPassword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationResult {
    Registered(Account),
    InvalidLogin,
    InvalidPassword,
    InvalidNick,
    AlreadyRegistered,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountFile {
    format_version: u32,
    next_user_id: u64,
    accounts: Vec<Account>,
}

impl Default for AccountFile {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            next_user_id: FIRST_USER_ID,
            accounts: Vec::new(),
        }
    }
}

struct State {
    file: AccountFile,
    last_signed_in: Option<String>,
}

pub struct AccountStore {
    path: PathBuf,
    state: Mutex<State>,
}

impl AccountStore {
    pub fn load(data_folder: &Path) -> Result<Self> {
        fs::create_dir_all(data_folder)?;
        let path = data_folder.join(ACCOUNT_FILE);
        let file = if path.exists() {
            let file: AccountFile = serde_json::from_str(&fs::read_to_string(&path)?)
                .map_err(|error| ServerError::Message(format!("{}: {error}", path.display())))?;
            if file.format_version != FORMAT_VERSION {
                return Err(ServerError::Message(format!(
                    "{}: unsupported account file version {}",
                    path.display(),
                    file.format_version
                )));
            }
            file
        } else {
            AccountFile::default()
        };
        Ok(Self {
            path,
            state: Mutex::new(State {
                file,
                last_signed_in: None,
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn sign_in(&self, login: &str, password: &str) -> SignInResult {
        let mut state = self.lock();
        let Some(account) = find_login(&state.file, login) else {
            return SignInResult::UnknownLogin;
        };
        if !verify_password(password, &account.password_hash) {
            return SignInResult::WrongPassword;
        }
        state.last_signed_in = Some(account.user_id.clone());
        SignInResult::SignedIn(account)
    }

    pub fn register(&self, login: &str, password: &str, nick: &str) -> Result<RegistrationResult> {
        let login = login.trim();
        let Some(nick) = normalized_nickname(nick) else {
            return Ok(RegistrationResult::InvalidNick);
        };
        if login.is_empty()
            || login
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Ok(RegistrationResult::InvalidLogin);
        }
        if password.is_empty() {
            return Ok(RegistrationResult::InvalidPassword);
        }

        let mut state = self.lock();
        if find_login(&state.file, login).is_some() {
            return Ok(RegistrationResult::AlreadyRegistered);
        }
        let account = Account {
            login: login.to_string(),
            user_id: state.file.next_user_id.to_string(),
            nick,
            password_hash: hash_password(password)?,
            created: unix_time().to_string(),
        };
        let mut file = AccountFile {
            format_version: state.file.format_version,
            next_user_id: state.file.next_user_id + 1,
            accounts: state.file.accounts.clone(),
        };
        file.accounts.push(account.clone());
        save(&self.path, &file)?;
        state.file = file;
        Ok(RegistrationResult::Registered(account))
    }

    pub fn rename(&self, user_id: &str, nick: &str) -> Result<RenameResult> {
        let Some(nick) = normalized_nickname(nick) else {
            return Ok(RenameResult::InvalidNick);
        };
        let mut state = self.lock();
        let Some(index) = state
            .file
            .accounts
            .iter()
            .position(|account| account.user_id == user_id)
        else {
            return Ok(RenameResult::NotFound);
        };
        if state.file.accounts[index].nick == nick {
            return Ok(RenameResult::Updated);
        }
        let mut file = AccountFile {
            format_version: state.file.format_version,
            next_user_id: state.file.next_user_id,
            accounts: state.file.accounts.clone(),
        };
        file.accounts[index].nick = nick;
        save(&self.path, &file)?;
        state.file = file;
        Ok(RenameResult::Updated)
    }

    pub fn remove(&self, user_id: &str) -> Result<bool> {
        let mut state = self.lock();
        let accounts: Vec<Account> = state
            .file
            .accounts
            .iter()
            .filter(|account| account.user_id != user_id)
            .cloned()
            .collect();
        if accounts.len() == state.file.accounts.len() {
            return Ok(false);
        }
        let file = AccountFile {
            format_version: state.file.format_version,
            next_user_id: state.file.next_user_id,
            accounts,
        };
        save(&self.path, &file)?;
        state.file = file;
        if state.last_signed_in.as_deref() == Some(user_id) {
            state.last_signed_in = None;
        }
        Ok(true)
    }

    /// The account that most recently signed in during this run.
    pub fn last_signed_in(&self) -> Option<Account> {
        let state = self.lock();
        state
            .last_signed_in
            .as_deref()
            .and_then(|user_id| by_user_id(&state.file, user_id))
    }

    pub fn all(&self) -> Vec<Account> {
        self.lock().file.accounts.clone()
    }

    pub fn by_user_id(&self, user_id: &str) -> Option<Account> {
        by_user_id(&self.lock().file, user_id)
    }

    pub fn by_login(&self, login: &str) -> Option<Account> {
        let state = self.lock();
        find_login(&state.file, login)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameResult {
    Updated,
    InvalidNick,
    NotFound,
}

/// A nickname without surrounding spaces, at most 16 characters, no control characters.
pub fn normalized_nickname(nick: &str) -> Option<String> {
    let nick = nick.trim();
    if nick.is_empty()
        || nick.chars().count() > NICK_MAX_CHARS
        || nick.chars().any(char::is_control)
    {
        return None;
    }
    Some(nick.to_string())
}

fn find_login(file: &AccountFile, login: &str) -> Option<Account> {
    let key = login.trim().to_lowercase();
    file.accounts
        .iter()
        .find(|account| account.login.to_lowercase() == key)
        .cloned()
}

fn by_user_id(file: &AccountFile, user_id: &str) -> Option<Account> {
    file.accounts
        .iter()
        .find(|account| account.user_id == user_id)
        .cloned()
}

fn save(path: &Path, file: &AccountFile) -> Result<()> {
    let text = serde_json::to_string_pretty(file)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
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

    fn store() -> (tempfile::TempDir, AccountStore) {
        let folder = tempfile::tempdir().unwrap();
        let store = AccountStore::load(folder.path()).unwrap();
        (folder, store)
    }

    #[test]
    fn registers_and_signs_in_without_regard_to_case() {
        let (_folder, store) = store();
        let RegistrationResult::Registered(account) =
            store.register("Player", "secret", "Player One").unwrap()
        else {
            panic!("registration failed");
        };
        assert_eq!(account.user_id, FIRST_USER_ID.to_string());
        assert_eq!(account.nick, "Player One");
        assert_eq!(
            store.sign_in("player", "secret"),
            SignInResult::SignedIn(account.clone())
        );
        assert_eq!(
            store.sign_in("player", "wrong"),
            SignInResult::WrongPassword
        );
        assert_eq!(
            store.sign_in("nobody", "secret"),
            SignInResult::UnknownLogin
        );
        assert_eq!(store.last_signed_in(), Some(account));
    }

    #[test]
    fn accounts_survive_a_reload_and_ids_keep_increasing() {
        let folder = tempfile::tempdir().unwrap();
        let first = {
            let store = AccountStore::load(folder.path()).unwrap();
            let RegistrationResult::Registered(account) = store.register("a", "1", "A").unwrap()
            else {
                panic!("registration failed");
            };
            account.user_id
        };
        let store = AccountStore::load(folder.path()).unwrap();
        assert_eq!(store.all().len(), 1);
        let RegistrationResult::Registered(second) = store.register("b", "2", "B").unwrap() else {
            panic!("registration failed");
        };
        assert_ne!(first, second.user_id);
        assert!(store
            .sign_in("a", "1")
            .eq(&SignInResult::SignedIn(store.by_login("a").unwrap())));
    }

    #[test]
    fn registration_validates_its_fields() {
        let (_folder, store) = store();
        assert_eq!(
            store.register(" ", "x", "nick").unwrap(),
            RegistrationResult::InvalidLogin
        );
        assert_eq!(
            store.register("has space", "x", "nick").unwrap(),
            RegistrationResult::InvalidLogin
        );
        assert_eq!(
            store.register("login", "", "nick").unwrap(),
            RegistrationResult::InvalidPassword
        );
        assert_eq!(
            store.register("login", "x", "12345678901234567").unwrap(),
            RegistrationResult::InvalidNick
        );
        assert_eq!(
            store.register("login", "x", "bad\u{7}nick").unwrap(),
            RegistrationResult::InvalidNick
        );
        assert!(matches!(
            store.register("login", "x", "nick").unwrap(),
            RegistrationResult::Registered(_)
        ));
        assert_eq!(
            store.register("LOGIN", "y", "other").unwrap(),
            RegistrationResult::AlreadyRegistered
        );
    }

    #[test]
    fn rename_and_remove_update_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let store = AccountStore::load(folder.path()).unwrap();
        let RegistrationResult::Registered(account) = store.register("login", "x", "old").unwrap()
        else {
            panic!("registration failed");
        };
        assert_eq!(
            store.rename(&account.user_id, "new").unwrap(),
            RenameResult::Updated
        );
        assert_eq!(store.by_user_id(&account.user_id).unwrap().nick, "new");
        assert_eq!(
            store.rename(&account.user_id, "  ").unwrap(),
            RenameResult::InvalidNick
        );
        assert_eq!(
            store.rename("missing", "new").unwrap(),
            RenameResult::NotFound
        );
        assert!(store.remove(&account.user_id).unwrap());
        assert!(!store.remove(&account.user_id).unwrap());
        assert_eq!(AccountStore::load(folder.path()).unwrap().all().len(), 0);
    }
}
