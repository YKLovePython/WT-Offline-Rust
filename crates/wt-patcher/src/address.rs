//! Rewrite one configuration string that names a Gaijin server so that it names the local
//! server instead. Only values that clearly are server addresses are touched:
//!
//! ```text
//! http(s)://host[:port]/path -> http://127.0.0.1:<port>/host/path   (Gaijin domain or external IP)
//! ws(s)://host[:port]/path   -> ws://127.0.0.1:<port>/host/path
//! host:port                  -> 127.0.0.1:<port>                    (raw TCP endpoints)
//! ```
//!
//! Bare Gaijin host names without a port are left alone so the client keeps their Host header
//! and SNI; the network hook (not part of this crate yet) resolves them locally. Everything
//! else (file patterns, placeholders such as `https://not.used`, DNS server IPs) is untouched.

use wt_blk::{BlkBlock, BlkText, BlkValue};

use crate::endpoint::{LocalEndpoint, Scheme};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressChange {
    pub path: String,
    pub before: String,
    pub after: String,
}

/// Rewrite every server address among the string parameters of `root`, in place.
pub fn redirect_addresses(
    root: &mut BlkBlock,
    endpoint: &LocalEndpoint,
    path_prefix: &[&str],
) -> Vec<AddressChange> {
    let mut changes = Vec::new();
    let mut path: Vec<String> = path_prefix.iter().map(|part| (*part).to_string()).collect();
    walk(root, &mut path, endpoint, &mut changes);
    changes
}

fn walk(
    block: &mut BlkBlock,
    path: &mut Vec<String>,
    endpoint: &LocalEndpoint,
    changes: &mut Vec<AddressChange>,
) {
    for param in &mut block.params {
        let BlkValue::String(text) = &param.value else {
            continue;
        };
        let Some(value) = text.as_str() else {
            continue;
        };
        let Some(rewritten) = rewrite_address(value, endpoint) else {
            continue;
        };
        if rewritten == value {
            continue;
        }
        let mut where_ = path.clone();
        where_.push(param.name.to_string_lossy().into_owned());
        changes.push(AddressChange {
            path: where_.join("/"),
            before: value.to_string(),
            after: rewritten.clone(),
        });
        param.value = BlkValue::String(BlkText::from(rewritten));
    }

    for child in &mut block.blocks {
        path.push(child.name.to_string_lossy().into_owned());
        walk(child, path, endpoint, changes);
        path.pop();
    }
}

/// gaijin.ops is Gaijin's internal domain, used by the internal test environments.
const GAIJIN_DOMAINS: &[&str] = &[
    "gaijin.net",
    "gaijinent.com",
    "warthunder.com",
    "gaijin.ops",
];

pub fn rewrite_address(value: &str, endpoint: &LocalEndpoint) -> Option<String> {
    if let Some(parts) = split_url(value) {
        let host = parts.authority_host.to_ascii_lowercase();
        if !is_server_host(&host) {
            return None;
        }
        let scheme = if parts.scheme.to_ascii_lowercase().starts_with("ws") {
            Scheme::Ws
        } else {
            Scheme::Http
        };
        let path = if parts.path.is_empty() {
            "/"
        } else {
            parts.path
        };
        return Some(endpoint.local_url(&host, path, scheme));
    }
    if let Some(host) = host_of_host_port(value) {
        if is_server_host(&host.to_ascii_lowercase()) {
            return Some(endpoint.host_port());
        }
    }
    None
}

struct UrlParts<'a> {
    scheme: &'a str,
    /// The host part of the authority, without an optional port.
    authority_host: &'a str,
    /// Everything from the first `/`, `?` or `#`; empty when there is none.
    path: &'a str,
}

fn split_url(value: &str) -> Option<UrlParts<'_>> {
    let (scheme, rest) = value.split_once("://")?;
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "ws" | "wss"
    ) {
        return None;
    }
    let authority_end = rest.find(&['/', '?', '#'][..]).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    if authority.is_empty() {
        return None;
    }
    let host = match authority.split_once(':') {
        None => authority,
        Some((host, port)) => {
            if host.is_empty() || port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            host
        }
    };
    if host.is_empty() {
        return None;
    }
    Some(UrlParts {
        scheme,
        authority_host: host,
        path,
    })
}

fn host_of_host_port(value: &str) -> Option<&str> {
    let (host, port) = value.split_once(':')?;
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
    {
        return None;
    }
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(host)
}

fn is_server_host(host: &str) -> bool {
    is_gaijin_domain(host) || (is_ipv4(host) && !host.starts_with("127."))
}

fn is_gaijin_domain(host: &str) -> bool {
    GAIJIN_DOMAINS
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            (1..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endpoint::local_endpoint;

    fn endpoint() -> LocalEndpoint {
        local_endpoint(47115).unwrap()
    }

    #[test]
    fn gaijin_urls_become_local_urls_with_the_host_as_path() {
        assert_eq!(
            rewrite_address("https://api.gaijinent.com/char?x=1", &endpoint()).as_deref(),
            Some("http://127.0.0.1:47115/api.gaijinent.com/char?x=1")
        );
        assert_eq!(
            rewrite_address("wss://events.warthunder.com/ws", &endpoint()).as_deref(),
            Some("ws://127.0.0.1:47115/events.warthunder.com/ws")
        );
        assert_eq!(
            rewrite_address("HTTPS://LOGIN.GAIJIN.NET:443/x", &endpoint()).as_deref(),
            Some("http://127.0.0.1:47115/login.gaijin.net/x")
        );
    }

    #[test]
    fn raw_tcp_endpoints_become_the_local_host_and_port() {
        assert_eq!(
            rewrite_address("matching.warthunder.com:20010", &endpoint()).as_deref(),
            Some("127.0.0.1:47115")
        );
        assert_eq!(
            rewrite_address("203.0.113.7:80", &endpoint()).as_deref(),
            Some("127.0.0.1:47115")
        );
    }

    #[test]
    fn unrelated_values_are_left_alone() {
        for value in [
            "https://not.used",
            "127.0.0.1:80",
            "8.8.8.8",
            "yupmaster.gaijinent.com",
            "*.blk",
            "C:/games/war thunder",
            "host:notaport",
        ] {
            assert_eq!(rewrite_address(value, &endpoint()), None, "{value}");
        }
    }
}
