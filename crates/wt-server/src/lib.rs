//! Local server for WT-Offline: emulates Gaijin's servers on this machine so the unmodified
//! game signs in, loads the profile and sends player actions as it would online.
//!
//! Ported from WT-Offline `apps/server` (AGPL-3.0-or-later). This first step covers the
//! transport (plain HTTP and TLS on one loopback port), local accounts, sign-in and
//! registration; the char actions themselves answer an empty BLK until they are ported.

pub mod accounts;
pub mod actions;
pub mod battle;
pub mod char;
pub mod chat;
pub mod cloud_settings;
pub mod crew;
pub mod datasets;
pub mod decor;
pub mod dldata;
pub mod error;
pub mod game;
pub mod game_data;
pub mod game_modes;
pub mod http;
pub mod items;
pub mod login;
pub mod matching;
pub mod modifications;
pub mod password;
pub mod player_card;
pub mod price_table;
pub mod profile;
pub mod profile_rules;
pub mod profiles;
pub mod registration;
pub mod repair;
pub mod research;
pub mod router;
pub mod saves;
pub mod server;
pub mod target;
pub mod tls;
pub mod transport;
pub mod unlocks;
pub mod util;
pub mod web;

pub use accounts::{
    normalized_nickname, Account, AccountStore, RegistrationResult, RenameResult, SignInResult,
    ACCOUNT_FILE,
};
pub use actions::{decode_payload, ActionContext, CharActions, CharAnswer};
pub use char::CharService;
pub use chat::IrcServer;
pub use cloud_settings::{
    build_container_blk, compute_content_hash, is_pbbd_stream, parse_pbbd_bulk_uploads,
    unpack_cloud_blk, CloudSettingsStore, GblkUpload,
};
pub use crew::CrewSkillCatalogue;
pub use decor::{DecorKind, DecorShop};
pub use dldata::DownloadableContentService;
pub use error::{Result, ServerError};
pub use game::{GameFiles, GamePack, CHAR_PACK};
pub use game_data::{GameData, GameDataCache};
pub use http::{Request, Response};
pub use items::{ItemCatalogue, ItemDefinition};
pub use login::{user_id_from_jwt, user_id_from_token, LoginService};
pub use matching::{handle_matching, MatchingService};
pub use password::{hash_password, verify_password};
pub use profile::{client_profile, new_profile, StartingContent};
pub use profiles::PlayerProfiles;
pub use registration::{RegistrationService, REGISTRATION_PAGE, REGISTRATION_PATH};
pub use repair::RepairRules;
pub use research::{Refusal, ResearchRules, RuleOutcome, TechTree};
pub use router::{Router, Service};
pub use saves::SaveStore;
pub use server::{data_paths, start_server, RunningServer, ServerOptions, LOOPBACK};
pub use tls::{credential_paths, load_or_create_credentials};
pub use transport::Connections;
pub use unlocks::UnlockShop;
pub use web::{WebUiService, HEALTH_PATH, UI_PREFIX};
