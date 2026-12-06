//! The local account registration page and its JSON endpoint.
//!
//! The page is opened by the game's built-in browser at `/register`; the form posts to
//! `/_wto/register`. Only loopback hosts are accepted, and the request must be JSON with an
//! `Origin` that matches the page's own origin, so another web page cannot create accounts.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::{AccountStore, RegistrationResult};
use crate::http::{Request, Response};
use crate::router::Service;

pub const REGISTRATION_PATH: &str = "/_wto/register";
pub const REGISTRATION_PAGE: &str = "/register";
const MAX_REQUEST_BYTES: usize = 8192;

const PAGE: &[u8] = include_bytes!("assets/register.html");
const COMMON_CSS: &[u8] = include_bytes!("assets/common.css");
const REGISTER_CSS: &[u8] = include_bytes!("assets/register.css");
const REGISTER_JS: &[u8] = include_bytes!("assets/register.js");

/// The static files the registration page references.
pub fn ui_file(name: &str) -> Option<(&'static str, &'static [u8])> {
    match name {
        "common.css" => Some(("text/css; charset=utf-8", COMMON_CSS)),
        "register.css" => Some(("text/css; charset=utf-8", REGISTER_CSS)),
        "register.js" => Some(("text/javascript; charset=utf-8", REGISTER_JS)),
        _ => None,
    }
}

pub struct RegistrationService {
    accounts: Arc<AccountStore>,
}

impl RegistrationService {
    pub fn new(accounts: Arc<AccountStore>) -> Self {
        Self { accounts }
    }

    fn register(&self, request: &Request) -> Response {
        if request.method != "POST" {
            return reply(405, json!({ "error": "method" }));
        }
        let Some(host) = request.header("host") else {
            return reply(403, json!({ "error": "origin" }));
        };
        if !is_loopback_host(host) {
            return reply(403, json!({ "error": "origin" }));
        }
        if let Some(origin) = request.header("origin") {
            if !origin.eq_ignore_ascii_case(&format!("http://{host}")) {
                return reply(403, json!({ "error": "origin" }));
            }
        }
        let is_json = request.header("content-type").is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        });
        if !is_json || request.body.len() > MAX_REQUEST_BYTES {
            return reply(400, json!({ "error": "invalid-input" }));
        }

        let body: Value = match serde_json::from_slice(&request.body) {
            Ok(body) => body,
            Err(_) => return reply(400, json!({ "error": "invalid-input" })),
        };
        let field = |name: &str| body.get(name).and_then(Value::as_str);
        let (Some(login), Some(password), Some(nick)) =
            (field("login"), field("password"), field("nick"))
        else {
            return reply(400, json!({ "error": "invalid-input" }));
        };

        match self.accounts.register(login, password, nick) {
            Ok(RegistrationResult::Registered(account)) => reply(
                201,
                json!({ "userId": account.user_id, "nick": account.nick }),
            ),
            Ok(RegistrationResult::AlreadyRegistered) => {
                reply(409, json!({ "error": "already-registered" }))
            }
            Ok(RegistrationResult::InvalidLogin) => reply(400, json!({ "error": "invalid-login" })),
            Ok(RegistrationResult::InvalidPassword) => {
                reply(400, json!({ "error": "invalid-password" }))
            }
            Ok(RegistrationResult::InvalidNick) => reply(400, json!({ "error": "invalid-nick" })),
            Err(error) => {
                eprintln!("[registration] saving the account failed: {error}");
                reply(500, json!({ "error": "failed" }))
            }
        }
    }
}

impl Service for RegistrationService {
    fn name(&self) -> &str {
        "registration"
    }

    fn accepts(&self, request: &Request) -> bool {
        request.original_host.is_none()
            && ((request.path == REGISTRATION_PAGE && request.method == "GET")
                || request.path == REGISTRATION_PATH)
    }

    fn handle(&self, request: &Request) -> Response {
        if request.path == REGISTRATION_PAGE {
            return Response::bytes(200, "text/html; charset=utf-8", PAGE.to_vec())
                .with_header(
                    "content-security-policy",
                    "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
                )
                .with_header("cache-control", "no-store");
        }
        self.register(request)
    }
}

fn reply(status: u16, payload: Value) -> Response {
    Response::json(status, &payload).with_header("cache-control", "no-store")
}

fn is_loopback_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    match host.split_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => {
            name == "localhost" || name == "127.0.0.1"
        }
        _ => host == "localhost" || host == "127.0.0.1",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> (tempfile::TempDir, RegistrationService) {
        let folder = tempfile::tempdir().unwrap();
        let accounts = Arc::new(AccountStore::load(folder.path()).unwrap());
        (folder, RegistrationService::new(accounts))
    }

    fn request(method: &str, path: &str, body: &str) -> Request {
        Request {
            method: method.to_string(),
            original_host: None,
            path: path.to_string(),
            query: Vec::new(),
            headers: vec![
                ("host".to_string(), "127.0.0.1:47115".to_string()),
                ("content-type".to_string(), "application/json".to_string()),
            ],
            body: body.as_bytes().to_vec(),
            version: "HTTP/1.1".to_string(),
        }
    }

    #[test]
    fn creates_an_account() {
        let (_folder, service) = service();
        let response = service.handle(&request(
            "POST",
            REGISTRATION_PATH,
            r#"{"login":"me","password":"pw","nick":"Me"}"#,
        ));
        assert_eq!(response.status, 201);
        let body: Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(body["nick"], "Me");
        assert!(body["userId"].as_str().is_some());
    }

    #[test]
    fn a_second_account_with_the_same_login_is_a_conflict() {
        let (_folder, service) = service();
        let body = r#"{"login":"me","password":"pw","nick":"Me"}"#;
        assert_eq!(
            service
                .handle(&request("POST", REGISTRATION_PATH, body))
                .status,
            201
        );
        assert_eq!(
            service
                .handle(&request("POST", REGISTRATION_PATH, body))
                .status,
            409
        );
    }

    #[test]
    fn foreign_pages_cannot_register() {
        let (_folder, service) = service();
        let mut request = request(
            "POST",
            REGISTRATION_PATH,
            r#"{"login":"me","password":"pw","nick":"Me"}"#,
        );
        request
            .headers
            .push(("origin".to_string(), "https://evil.example".to_string()));
        assert_eq!(service.handle(&request).status, 403);
        request.headers.retain(|(name, _)| name != "origin");
        request.headers[0].1 = "10.0.0.5:47115".to_string();
        assert_eq!(service.handle(&request).status, 403);
    }

    #[test]
    fn the_page_is_served_with_a_policy() {
        let (_folder, service) = service();
        let response = service.handle(&request("GET", REGISTRATION_PAGE, ""));
        assert_eq!(response.status, 200);
        assert!(String::from_utf8_lossy(&response.body).contains("Create a local account"));
        assert!(response
            .headers
            .iter()
            .any(|(name, _)| name == "content-security-policy"));
    }

    #[test]
    fn malformed_bodies_are_rejected() {
        let (_folder, service) = service();
        for body in [
            "{}",
            r#"{"login":1,"password":"pw","nick":"Me"}"#,
            "not json",
        ] {
            assert_eq!(
                service
                    .handle(&request("POST", REGISTRATION_PATH, body))
                    .status,
                400
            );
        }
    }
}
