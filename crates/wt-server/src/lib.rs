//! Local server for WT-Offline: emulates Gaijin's servers on this machine so the unmodified
//! game signs in, loads the profile and sends player actions as it would online.
//!
//! Ported from WT-Offline `apps/server` (AGPL-3.0-or-later). This first step covers the
//! transport (plain HTTP and TLS on one loopback port), local accounts, sign-in and
//! registration; the char actions themselves answer an empty BLK until they are ported.

pub mod accounts;
pub mod char;
pub mod error;
pub mod http;
pub mod login;
pub mod password;
pub mod registration;
pub mod router;
pub mod server;
pub mod target;
pub mod tls;
pub mod transport;
pub mod util;
pub mod web;

pub use accounts::{
    normalized_nickname, Account, AccountStore, RegistrationResult, RenameResult, SignInResult,
    ACCOUNT_FILE,
};
pub use char::CharService;
pub use error::{Result, ServerError};
pub use http::{Request, Response};
pub use login::{user_id_from_jwt, user_id_from_token, LoginService};
pub use password::{hash_password, verify_password};
pub use registration::{RegistrationService, REGISTRATION_PAGE, REGISTRATION_PATH};
pub use router::{Router, Service};
pub use server::{data_paths, start_server, RunningServer, ServerOptions, LOOPBACK};
pub use tls::{credential_paths, load_or_create_credentials};
pub use transport::Connections;
pub use web::{WebUiService, HEALTH_PATH, UI_PREFIX};
