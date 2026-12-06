//! The char service: profiles and player actions.
//!
//! The client names the action in the request header `action` and identifies the player by
//! `uidhint`, the user id from the sign-in answer. An action with no handler yet gets a data
//! answer holding an empty BLK; the client's `handleReqResult` accepts any 200 answer that is
//! not `!ERROR:` or `!RETRY`, so this lets the client continue and shows what it asks for next.

use wt_blk::{empty_block, encode_blk};

use crate::http::{Request, Response};
use crate::router::Service;

/// A data answer of the char service starts with one byte naming the compression method;
/// `i` means "not compressed".
const MARKER_NONE: u8 = b'i';

pub struct CharService;

impl CharService {
    pub fn new() -> Self {
        Self
    }
}

impl Default for CharService {
    fn default() -> Self {
        Self::new()
    }
}

impl Service for CharService {
    fn name(&self) -> &str {
        "char"
    }

    fn accepts(&self, request: &Request) -> bool {
        request.original_host.as_deref().is_some_and(is_char_host)
    }

    fn handle(&self, _request: &Request) -> Response {
        let encoded = match encode_blk(&empty_block("")) {
            Ok(encoded) => encoded,
            Err(error) => return Response::text(500, format!("empty BLK: {error}")),
        };
        let mut body = Vec::with_capacity(encoded.len() + 1);
        body.push(MARKER_NONE);
        body.extend_from_slice(&encoded);
        Response::bytes(200, "application/octet-stream", body)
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
        let service = CharService::new();
        assert!(service.accepts(&request(Some("char-lw-01.warthunder.com"))));
        assert!(service.accepts(&request(Some("char-2.warthunder.com"))));
        assert!(!service.accepts(&request(Some("login.gaijin.net"))));
        assert!(!service.accepts(&request(Some("char-.warthunder.com"))));
        assert!(!service.accepts(&request(None)));
    }

    #[test]
    fn an_unknown_action_answers_an_empty_blk() {
        let service = CharService::new();
        let response = service.handle(&request(Some("char-lw-01.warthunder.com")));
        assert_eq!(response.status, 200);
        assert_eq!(response.body.first(), Some(&MARKER_NONE));
        let decoded = wt_blk::decode_blk(&response.body[1..], None).unwrap();
        assert!(decoded.blocks.is_empty());
        assert!(decoded.params.is_empty());
    }
}
