//! Small local web pages the launcher and the game open: the health check used to confirm the
//! server is up, and the shared CSS/JS of the registration page.

use serde_json::json;

use crate::http::{Request, Response};
use crate::registration::ui_file;
use crate::router::Service;

pub const HEALTH_PATH: &str = "/_wto/health";
pub const UI_PREFIX: &str = "/_wto/ui/";

pub struct WebUiService;

impl Service for WebUiService {
    fn name(&self) -> &str {
        "web-ui"
    }

    fn accepts(&self, request: &Request) -> bool {
        request.original_host.is_none()
            && (request.path == HEALTH_PATH
                || request
                    .path
                    .strip_prefix(UI_PREFIX)
                    .is_some_and(|name| ui_file(name).is_some()))
    }

    fn handle(&self, request: &Request) -> Response {
        if request.path == HEALTH_PATH {
            return Response::json(
                200,
                &json!({ "app": "wtools-server", "pid": std::process::id() }),
            );
        }
        let Some(name) = request.path.strip_prefix(UI_PREFIX) else {
            return Response::text(404, "not found");
        };
        match ui_file(name) {
            Some((content_type, bytes)) => Response::bytes(200, content_type, bytes.to_vec())
                .with_header("cache-control", "no-cache"),
            None => Response::text(404, "not found"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(path: &str) -> Request {
        Request {
            method: "GET".to_string(),
            original_host: None,
            path: path.to_string(),
            query: Vec::new(),
            headers: Vec::new(),
            body: Vec::new(),
            version: "HTTP/1.1".to_string(),
        }
    }

    #[test]
    fn health_names_this_process() {
        let response = WebUiService.handle(&request(HEALTH_PATH));
        assert_eq!(response.status, 200);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(body["app"], "wtools-server");
        assert_eq!(body["pid"], std::process::id());
    }

    #[test]
    fn only_the_listed_ui_files_are_served() {
        let service = WebUiService;
        assert!(service.accepts(&request("/_wto/ui/register.js")));
        assert!(!service.accepts(&request("/_wto/ui/../accounts.json")));
        assert_eq!(service.handle(&request("/_wto/ui/common.css")).status, 200);
    }
}
