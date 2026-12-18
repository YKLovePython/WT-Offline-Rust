//! The char service: profiles and player actions.
//!
//! The client names the action in the request header `action` and identifies the player by
//! `uidhint`, the user id from the sign-in answer. The action handlers live in
//! [`crate::actions`]; an action with no handler gets a data answer holding an empty BLK, which
//! the client accepts, so it continues and reveals what it asks for next.

use std::sync::Arc;

use crate::actions::{decode_payload, ActionContext, CharActions};
use crate::http::{Request, Response};
use crate::router::Service;

pub struct CharService {
    actions: Arc<CharActions>,
}

impl CharService {
    pub fn new(actions: Arc<CharActions>) -> Self {
        Self { actions }
    }
}

impl Service for CharService {
    fn name(&self) -> &str {
        "char"
    }

    fn accepts(&self, request: &Request) -> bool {
        request.original_host.as_deref().is_some_and(is_char_host)
    }

    fn handle(&self, request: &Request) -> Response {
        let payload = decode_payload(&request.body);
        let context = ActionContext {
            request,
            payload: payload.as_ref(),
        };
        let action = request.header("action").unwrap_or("");
        self.actions.dispatch(action, &context).into_response()
    }
}

/// `char-<name>.warthunder.com`, the host the client uses for player actions.
fn is_char_host(host: &str) -> bool {
    let Some(prefix) = host.strip_suffix(".warthunder.com") else {
        return false;
    };
    let Some(name) = prefix.strip_prefix("char-") else {
        return false;
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(host: Option<&str>) -> Request {
        Request {
            method: "POST".to_string(),
            original_host: host.map(str::to_string),
            path: "/char".to_string(),
            query: Vec::new(),
            headers: vec![("action".to_string(), "getInfo".to_string())],
            body: Vec::new(),
            version: "HTTP/1.1".to_string(),
        }
    }

    #[test]
    fn only_char_hosts_are_accepted() {
        let service = service();
        assert!(service.accepts(&request(Some("char-lw-01.warthunder.com"))));
        assert!(service.accepts(&request(Some("char-2.warthunder.com"))));
        assert!(!service.accepts(&request(Some("login.gaijin.net"))));
        assert!(!service.accepts(&request(Some("char-.warthunder.com"))));
        assert!(!service.accepts(&request(None)));
    }

    #[test]
    fn an_unknown_action_answers_an_empty_blk() {
        let service = service();
        let response = service.handle(&request(Some("char-lw-01.warthunder.com")));
        assert_eq!(response.status, 200);
        assert_eq!(response.body.first(), Some(&b'i'));
        let decoded = wt_blk::decode_blk(&response.body[1..], None).unwrap();
        assert!(decoded.blocks.is_empty());
        assert!(decoded.params.is_empty());
    }

    #[test]
    fn an_unknown_user_is_not_authorised_for_the_profile() {
        let service = service();
        let mut request = request(Some("char-lw-01.warthunder.com"));
        request.headers[0].1 = "cln_upd_entitlements_full".to_string();
        let response = service.handle(&request);
        assert_eq!(response.body, b"!ERROR:AUTH_REQ_ERROR");
    }

    fn service() -> CharService {
        let folder = tempfile::tempdir().unwrap();
        let accounts = Arc::new(crate::accounts::AccountStore::load(folder.path()).unwrap());
        let game = Arc::new(crate::game::GameFiles::new(None));
        let data = Arc::new(crate::game_data::GameDataCache::new(game.clone()));
        let profiles = Arc::new(crate::profiles::PlayerProfiles::open(
            folder.path(),
            game,
            data.clone(),
        ));
        let cloud = Arc::new(crate::cloud_settings::CloudSettingsStore::new(
            folder.path(),
        ));
        CharService::new(Arc::new(CharActions::new(accounts, profiles, cloud, data)))
    }
}
