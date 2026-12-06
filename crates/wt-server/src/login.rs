//! Sign-in for the yuplay2 login component.
//!
//! The component posts the login form to `/login.php` and reads a JSON object whose `status`
//! string decides the result (`CommonLoginAction::parseServerAnswer`). Fields read as strings
//! are sent as strings, the expiry as an integer. Other requests of the component answer
//! `ERROR` until they are implemented.

use std::sync::Arc;

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::accounts::{Account, AccountStore, SignInResult};
use crate::error::Result;
use crate::http::{Request, Response};
use crate::router::Service;
use crate::util::{base64url, hex_encode, random_bytes, unix_time};

type HmacSha256 = Hmac<Sha256>;

const LOGIN_HOSTS: &[&str] = &[
    "auth.gaijinent.com",
    "auth-fallback.gaijinent.com",
    "login.gaijin.net",
    "api.gaijinent.com",
    "yupmaster.gaijinent.com",
];
const SIGN_IN_PATH: &str = "/login.php";
const SESSION_LIFETIME_SECONDS: u64 = 365 * 24 * 60 * 60;

pub struct LoginService {
    accounts: Arc<AccountStore>,
    signing_key: [u8; 32],
}

impl LoginService {
    pub fn new(accounts: Arc<AccountStore>) -> Result<Self> {
        let mut signing_key = [0u8; 32];
        random_bytes(&mut signing_key).map_err(|error| {
            crate::error::ServerError::Message(format!("no random source: {error}"))
        })?;
        Ok(Self {
            accounts,
            signing_key,
        })
    }

    fn sign_in(&self, request: &Request) -> Response {
        let form = request.form();
        let field = |name: &str| {
            form.iter()
                .find(|(stored, _)| stored == name)
                .map(|(_, value)| value.as_str())
        };
        let login = field("login").unwrap_or("").trim();
        let password = field("password").unwrap_or("");
        if login.is_empty() {
            return yuplay_answer("LOGINERROR", json!({}));
        }

        match self.accounts.sign_in(login, password) {
            SignInResult::SignedIn(account) => {
                let credentials = self.issue_credentials(&account);
                yuplay_answer(
                    "OK",
                    json!({
                        "login": account.login,
                        "nick": account.nick,
                        "user_id": account.user_id,
                        "token": credentials.token,
                        "jwt": credentials.jwt,
                        // Local accounts are always email-verified, so the hangar never asks.
                        "tags": "email_verified",
                        "lang": "en",
                        "country": "",
                        "token_exp": credentials.expires,
                        "nickorig": account.nick,
                        "nicksfx": "",
                        "meta": {},
                    }),
                )
            }
            SignInResult::UnknownLogin | SignInResult::WrongPassword => {
                yuplay_answer("LOGINERROR", json!({}))
            }
        }
    }

    fn issue_credentials(&self, account: &Account) -> SessionCredentials {
        let issued = unix_time();
        let expires = issued + SESSION_LIFETIME_SECONDS;
        let user_id: u64 = account.user_id.parse().unwrap_or(0);
        let mut random = [0u8; 8];
        let _ = random_bytes(&mut random);
        let token = format!("{user_id:016x}{}", hex_encode(&random));

        let header = base64url(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = base64url(
            serde_json::to_vec(&json!({
                "uid": account.user_id,
                "nick": account.nick,
                "iat": issued,
                "exp": expires,
            }))
            .unwrap_or_default()
            .as_slice(),
        );
        let signing_input = format!("{header}.{payload}");
        let mut mac = HmacSha256::new_from_slice(&self.signing_key).expect("HMAC accepts any key");
        mac.update(signing_input.as_bytes());
        let signature = base64url(&mac.finalize().into_bytes());
        SessionCredentials {
            token,
            jwt: format!("{signing_input}.{signature}"),
            expires,
        }
    }
}

impl Service for LoginService {
    fn name(&self) -> &str {
        "login"
    }

    fn accepts(&self, request: &Request) -> bool {
        match &request.original_host {
            Some(host) => LOGIN_HOSTS.contains(&host.as_str()),
            None => request.path.ends_with(".php"),
        }
    }

    fn handle(&self, request: &Request) -> Response {
        if request.method == "POST" && request.path == SIGN_IN_PATH {
            self.sign_in(request)
        } else {
            yuplay_answer("ERROR", json!({}))
        }
    }
}

struct SessionCredentials {
    token: String,
    jwt: String,
    expires: u64,
}

fn yuplay_answer(status: &str, fields: Value) -> Response {
    let mut body = match fields {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    body.insert("status".to_string(), Value::String(status.to_string()));
    Response::json(200, &Value::Object(body))
}

/// The user id encoded in a session token issued here; `None` for any other text.
pub fn user_id_from_token(token: &str) -> Option<String> {
    if token.len() != 32 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let id = u64::from_str_radix(&token[..16], 16).ok()?;
    (id > 0).then(|| id.to_string())
}

/// The user id in the payload of a JWT issued here; the signature is not checked.
pub fn user_id_from_jwt(token: &str) -> Option<String> {
    use base64::Engine;
    let mut parts = token.split('.');
    parts.next()?;
    let payload = parts.next()?;
    parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let uid = value.get("uid")?.as_str()?;
    (!uid.is_empty() && uid.bytes().all(|byte| byte.is_ascii_digit())).then(|| uid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::RegistrationResult;

    fn request(method: &str, path: &str, host: Option<&str>, body: &str) -> Request {
        Request {
            method: method.to_string(),
            original_host: host.map(str::to_string),
            path: path.to_string(),
            query: Vec::new(),
            headers: vec![
                ("host".to_string(), "127.0.0.1:47115".to_string()),
                (
                    "content-type".to_string(),
                    "application/x-www-form-urlencoded".to_string(),
                ),
            ],
            body: body.as_bytes().to_vec(),
            version: "HTTP/1.1".to_string(),
        }
    }

    fn service() -> (tempfile::TempDir, LoginService, Account) {
        let folder = tempfile::tempdir().unwrap();
        let accounts = Arc::new(AccountStore::load(folder.path()).unwrap());
        let RegistrationResult::Registered(account) =
            accounts.register("player", "secret", "Player").unwrap()
        else {
            panic!("registration failed");
        };
        (folder, LoginService::new(accounts).unwrap(), account)
    }

    fn answer(response: &Response) -> Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    #[test]
    fn accepts_the_login_hosts_and_hostless_php_paths() {
        let (_folder, service, _account) = service();
        assert!(service.accepts(&request("POST", "/login.php", Some("login.gaijin.net"), "")));
        assert!(service.accepts(&request("POST", "/login.php", None, "")));
        assert!(!service.accepts(&request("POST", "/other.php", Some("example.com"), "")));
        assert!(!service.accepts(&request("POST", "/char", Some("char-1.warthunder.com"), "")));
    }

    #[test]
    fn a_successful_sign_in_answers_the_component_fields() {
        let (_folder, service, account) = service();
        let response = service.handle(&request(
            "POST",
            "/login.php",
            None,
            "login=player&password=secret",
        ));
        assert_eq!(response.status, 200);
        assert_eq!(
            response.headers,
            [(
                "content-type".to_string(),
                "application/json; charset=utf-8".to_string()
            )]
        );
        let answer = answer(&response);
        assert_eq!(answer["status"], "OK");
        assert_eq!(answer["login"], "player");
        assert_eq!(answer["nick"], "Player");
        assert_eq!(answer["user_id"], account.user_id);
        assert_eq!(answer["tags"], "email_verified");
        assert!(answer["token_exp"].as_u64().unwrap() > unix_time());
        let token = answer["token"].as_str().unwrap();
        assert_eq!(
            user_id_from_token(token).as_deref(),
            Some(account.user_id.as_str())
        );
        let jwt = answer["jwt"].as_str().unwrap();
        assert_eq!(
            user_id_from_jwt(jwt).as_deref(),
            Some(account.user_id.as_str())
        );
    }

    #[test]
    fn wrong_credentials_are_login_errors() {
        let (_folder, service, _account) = service();
        for body in [
            "login=player&password=wrong",
            "login=missing&password=secret",
            "password=x",
        ] {
            let response = service.handle(&request("POST", "/login.php", None, body));
            assert_eq!(answer(&response)["status"], "LOGINERROR", "{body}");
        }
    }

    #[test]
    fn other_component_requests_answer_error() {
        let (_folder, service, _account) = service();
        let response = service.handle(&request("GET", "/check.php", None, ""));
        assert_eq!(answer(&response)["status"], "ERROR");
    }
}
