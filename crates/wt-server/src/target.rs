//! Split a request into the original Gaijin host (when known), the path and the query.
//!
//! The patched game carries the original host as the first path segment
//! (`http://127.0.0.1:47115/char-lw-….warthunder.com/char`); connections the network hook
//! redirects keep their original URL, so their host is the `Host` header unless that names
//! this machine.

use crate::util::parse_pairs;

/// Hosts the patcher rewrites, and therefore the only first segments that are a host.
const GAIJIN_DOMAINS: &[&str] = &[
    "gaijin.net",
    "gaijinent.com",
    "warthunder.com",
    "gaijin.ops",
];

const LOCAL_HOSTS: &[&str] = &["127.0.0.1", "127.0.0.2", "localhost", "::1", "[::1]"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestTarget {
    pub original_host: Option<String>,
    pub path: String,
    pub query: Vec<(String, String)>,
}

pub fn parse_request_target(url: &str, host_header: Option<&str>) -> RequestTarget {
    let (path_and_query, absolute_host) = split_absolute(url);
    let (pathname, query_text) = match path_and_query.split_once('?') {
        Some((path, query)) => (path, query),
        None => (path_and_query, ""),
    };
    let segments: Vec<&str> = pathname.split('/').collect();
    let first = segments.get(1).copied().unwrap_or("").to_ascii_lowercase();
    if !first.is_empty() && is_host_segment(&first) {
        let path = format!("/{}", segments.get(2..).unwrap_or_default().join("/"));
        return RequestTarget {
            original_host: Some(first),
            path,
            query: parse_pairs(query_text),
        };
    }
    RequestTarget {
        original_host: absolute_host.or_else(|| header_host(host_header)),
        path: pathname.to_string(),
        query: parse_pairs(query_text),
    }
}

/// `http://host/path` (absolute form) becomes `(/path, Some(host))`.
fn split_absolute(url: &str) -> (&str, Option<String>) {
    for scheme in ["http://", "https://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            return match rest.split_once('/') {
                Some((host, _path)) => (&rest[host.len()..], Some(host.to_ascii_lowercase())),
                None => ("/", Some(rest.to_ascii_lowercase())),
            };
        }
    }
    (url, None)
}

fn is_host_segment(segment: &str) -> bool {
    is_ipv4(segment)
        || GAIJIN_DOMAINS
            .iter()
            .any(|domain| segment == *domain || segment.ends_with(&format!(".{domain}")))
}

fn is_ipv4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 3 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

fn header_host(header: Option<&str>) -> Option<String> {
    let host = header?.trim().to_ascii_lowercase();
    let host = if let Some(rest) = host.strip_prefix('[') {
        // IPv6 literal: keep the brackets, drop an optional port.
        match rest.split_once(']') {
            Some((address, _)) => format!("[{address}]"),
            None => host.clone(),
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name.to_string(),
            _ => host,
        }
    };
    (!host.is_empty() && !LOCAL_HOSTS.contains(&host.as_str())).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewritten_addresses_carry_the_host_as_first_segment() {
        let target = parse_request_target(
            "/char-lw-01.warthunder.com/char?x=1",
            Some("127.0.0.1:47115"),
        );
        assert_eq!(
            target.original_host.as_deref(),
            Some("char-lw-01.warthunder.com")
        );
        assert_eq!(target.path, "/char");
        assert_eq!(target.query, [("x".to_string(), "1".to_string())]);
    }

    #[test]
    fn a_plain_path_is_not_a_host() {
        let target = parse_request_target("/login.php", Some("127.0.0.1:47115"));
        assert_eq!(target.original_host, None);
        assert_eq!(target.path, "/login.php");
        assert!(target.query.is_empty());
    }

    #[test]
    fn the_host_header_names_the_original_server_off_loopback() {
        let target = parse_request_target("/char", Some("CHAR-LW-02.WARTHUNDER.COM:443"));
        assert_eq!(
            target.original_host.as_deref(),
            Some("char-lw-02.warthunder.com")
        );
        assert_eq!(target.path, "/char");
    }

    #[test]
    fn ipv4_host_segments_and_absolute_targets_are_understood() {
        let target = parse_request_target("/203.0.113.5/char", None);
        assert_eq!(target.original_host.as_deref(), Some("203.0.113.5"));
        assert_eq!(target.path, "/char");

        let target = parse_request_target("http://char-lw-03.warthunder.com/char?a=b", None);
        assert_eq!(
            target.original_host.as_deref(),
            Some("char-lw-03.warthunder.com")
        );
        assert_eq!(target.path, "/char");
        assert_eq!(target.query, [("a".to_string(), "b".to_string())]);
    }

    #[test]
    fn local_and_ipv6_hosts_are_ignored() {
        assert_eq!(
            parse_request_target("/x", Some("localhost:1")).original_host,
            None
        );
        assert_eq!(
            parse_request_target("/x", Some("[::1]:1")).original_host,
            None
        );
        assert_eq!(
            parse_request_target("/x", Some("[2001:db8::1]:1"))
                .original_host
                .as_deref(),
            Some("[2001:db8::1]")
        );
    }
}
