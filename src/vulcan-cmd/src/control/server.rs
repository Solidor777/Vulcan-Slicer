// SPDX-License-Identifier: GPL-3.0-only
//! The seam a remote server plugs into: it accepts calls from other programs, checks an access
//! key and forwards each call through a `ControlHandle`.

use std::net::SocketAddr;
use std::time::Instant;

use super::ControlHandle;

/// The only path a remote server answers, as written after the host and port of its address.
pub const MCP_PATH: &str = "/mcp";

/// The address a caller connects to for a server listening on `address`, for example
/// `http://127.0.0.1:47640/mcp`.
pub fn endpoint_url(address: SocketAddr) -> String {
    format!("http://{address}{MCP_PATH}")
}

/// A server that carries control calls from other programs.
pub trait RemoteServer {
    /// Makes a new access key, replacing the old one, and returns it.
    fn new_key(&self) -> Result<String, RemoteServerError>;

    /// Starts serving on a free local port. A call must carry `key`; each call is forwarded
    /// through `calls`. Returns the address the server listens on.
    fn start(&mut self, key: &str, calls: ControlHandle) -> Result<SocketAddr, RemoteServerError>;

    /// Stops serving and returns once the port is free.
    fn stop(&mut self);

    /// When the last call since the last `start` came in; the current time while a call is
    /// running, and none until a call comes in.
    fn last_call(&self) -> Option<Instant>;
}

/// Why a server could not start or make a key.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RemoteServerError {
    /// Every port from `first` to `last` is in use.
    #[error("no free port from {first} to {last}")]
    NoFreePort {
        /// The first port tried.
        first: u16,
        /// The last port tried.
        last: u16,
    },
    /// The server failed for another reason.
    #[error("{0}")]
    Failed(String),
}
