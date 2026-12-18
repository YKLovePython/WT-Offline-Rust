//! Downloadable content (dldata): there is no CDN offline, so the index list and every file
//! on the dldata hosts are answered with 404.
//!
//! Ported from WT-Offline `apps/server/src/downloadable-content/downloadable-content-service.ts`
//! (AGPL-3.0-or-later).

use crate::http::{Request, Response};
use crate::router::Service;

pub struct DownloadableContentService;

impl DownloadableContentService {
    fn matches_domain(host: &str, prefix: &str) -> bool {
        let Some(rest) = host.strip_prefix(prefix) else {
            return false;
        };
        let Some((label, domain)) = rest.split_once('.') else {
            return false;
        };
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return false;
        }
        domain == "warthunder.com" || domain == "cdn.gaijin.net"
    }

    fn is_info_path(path: &str) -> bool {
        let Some(rest) = path.strip_prefix('/') else {
            return false;
        };
        let Some(segment) = rest.strip_suffix("/dldata_s.info") else {
            return false;
        };
        !segment.is_empty()
            && segment.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
            })
    }
}

impl Service for DownloadableContentService {
    fn name(&self) -> &str {
        "dldata"
    }

    fn accepts(&self, request: &Request) -> bool {
        let Some(host) = request.original_host.as_deref() else {
            return false;
        };
        if request.method != "GET" {
            return false;
        }
        (Self::matches_domain(host, "public-configs") && Self::is_info_path(&request.path))
            || Self::matches_domain(host, "dldata")
    }

    fn handle(&self, _request: &Request) -> Response {
        Response::text(404, "not available offline")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, host: Option<&str>, path: &str) -> Request {
        Request {
            method: method.to_string(),
            original_host: host.map(str::to_string),
            path: path.to_string(),
            query: Vec::new(),
            headers: Vec::new(),
            body: Vec::new(),
            version: "HTTP/1.1".to_string(),
        }
    }

    #[test]
    fn only_cdn_hosts_are_accepted() {
        let service = DownloadableContentService;
        assert!(service.accepts(&request(
            "GET",
            Some("public-configs.warthunder.com"),
            "/abc/dldata_s.info"
        )));
        assert!(service.accepts(&request(
            "GET",
            Some("dldata-1.cdn.gaijin.net"),
            "/content/file.bin"
        )));
        assert!(!service.accepts(&request(
            "POST",
            Some("public-configs.warthunder.com"),
            "/abc/dldata_s.info"
        )));
        assert!(!service.accepts(&request(
            "GET",
            Some("public-configs.warthunder.com"),
            "/bad path/dldata_s.info"
        )));
        assert!(!service.accepts(&request("GET", Some("dldata.example.com"), "/x")));
        assert!(!service.accepts(&request("GET", None, "/x")));
        assert_eq!(
            service
                .handle(&request("GET", Some("dldata.warthunder.com"), "/x"))
                .status,
            404
        );
    }
}
