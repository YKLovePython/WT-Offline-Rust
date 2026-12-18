//! One listening port for every protocol the game uses.
//!
//! The first bytes of a connection decide the handler:
//! - `0x16` (TLS ClientHello) -> decrypt with the local certificate, then HTTP;
//! - first byte `1` (matching packet) -> not emulated yet, the connection is closed;
//! - an IRC handshake (`PASS`, `NICK`, `USER`, `CAP`, `PING`, `QUIT`) -> not emulated yet;
//! - everything else -> HTTP.

use std::collections::HashMap;
use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use rustls::{ServerConfig, ServerConnection, StreamOwned};

use crate::http::{serve_http, BufStream};
use crate::router::Router;

const TLS_HANDSHAKE: u8 = 0x16;
const MATCHING_PACKET: u8 = 1;

/// Open connections, so shutting the server down also drops the game's long-lived sockets.
pub struct Connections {
    open: Mutex<HashMap<u64, TcpStream>>,
    next_id: AtomicU64,
}

impl Connections {
    pub fn new() -> Self {
        Self {
            open: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// A guard that removes the connection from the registry when the handler ends.
    pub fn add(self: &Arc<Self>, stream: &TcpStream) -> Option<ConnectionGuard> {
        let clone = stream.try_clone().ok()?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, clone);
        Some(ConnectionGuard {
            registry: Arc::downgrade(self),
            id,
        })
    }

    pub fn shutdown_all(&self) {
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for stream in open.values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        open.clear();
    }

    pub fn len(&self) -> usize {
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for Connections {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ConnectionGuard {
    registry: Weak<Connections>,
    id: u64,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade() {
            registry
                .open
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&self.id);
        }
    }
}

/// Handle one accepted connection on its own thread.
pub fn handle_connection(
    stream: TcpStream,
    router: Arc<Router>,
    tls: Arc<ServerConfig>,
    matching: Arc<crate::matching::MatchingService>,
    log_requests: bool,
) -> io::Result<()> {
    let _ = stream.set_nodelay(true);
    let mut first = [0u8; 16];
    let peeked = stream.peek(&mut first)?;
    if peeked == 0 {
        return Ok(());
    }
    if first[0] == TLS_HANDSHAKE {
        let connection =
            ServerConnection::new(tls).map_err(|error| io::Error::other(error.to_string()))?;
        let tls_stream = StreamOwned::new(connection, stream);
        let mut stream = BufStream::new(tls_stream);
        return serve_http(&mut stream, &router, log_requests);
    }
    if first[0] == MATCHING_PACKET {
        return crate::matching::handle_matching(stream, matching, log_requests);
    }
    if starts_irc(&first[..peeked]) {
        return Ok(());
    }
    let mut stream = BufStream::new(stream);
    serve_http(&mut stream, &router, log_requests)
}

fn starts_irc(first: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&first[..first.len().min(5)]).to_ascii_uppercase();
    ["PASS ", "NICK ", "USER ", "CAP ", "PING ", "QUIT"]
        .iter()
        .any(|command| text.starts_with(command) || text.trim_end() == command.trim_end())
}

/// The address a listener bound to port 0 actually got.
pub fn local_addr(stream: &std::net::TcpListener) -> io::Result<SocketAddr> {
    stream.local_addr()
}
