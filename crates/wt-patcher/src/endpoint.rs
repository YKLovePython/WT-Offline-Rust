//! Where the local server listens.

use crate::error::{PatcherError, Result};

pub const LOOPBACK: &str = "127.0.0.1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEndpoint {
    pub host: String,
    pub port: u16,
}

/// The local server always listens on loopback; only the port changes.
pub fn local_endpoint(port: u16) -> Result<LocalEndpoint> {
    if port == 0 {
        return Err(PatcherError::layout(
            "the local server port must be between 1 and 65535",
        ));
    }
    Ok(LocalEndpoint {
        host: LOOPBACK.to_string(),
        port,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Ws,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Ws => "ws",
        }
    }
}

impl LocalEndpoint {
    /// `host:port` of the local server.
    pub fn host_port(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Local URL standing in for a Gaijin URL. The original host becomes the first path
    /// segment, so the local server can tell which Gaijin service a request was meant for even
    /// when two services use the same path (char and inventory both use "/char").
    pub fn local_url(&self, original_host: &str, original_path: &str, scheme: Scheme) -> String {
        let path = if original_path.starts_with('/') {
            original_path.to_string()
        } else {
            format!("/{original_path}")
        };
        format!(
            "{}://{}/{original_host}{path}",
            scheme.as_str(),
            self.host_port()
        )
    }
}
