//! Async Tor ControlPort client (`ADD_ONION NEW:ED25519-V3` / `DEL_ONION`).
//!
//! Enables `isotope server` (both in the Big-Logo Setup TUI and `--headless --auto-onion`)
//! to automatically provision an ephemeral or persistent v3 `.onion` service through a
//! locally running Tor daemon (`127.0.0.1:9051`) without manually editing `torrc`.

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// Result of a successful `ADD_ONION` provisioning call.
#[derive(Debug, Clone)]
pub struct ProvisionedOnion {
    /// Full `.onion` hostname (without port), e.g. `abcd...xyz.onion`.
    pub onion_hostname: String,
    /// Service ID (hostname without `.onion`), used for `DEL_ONION`.
    pub service_id: String,
    /// Virtual onion port exposed to Tor clients.
    pub virtual_port: u16,
    /// Local loopback target port where ISOTOPE Hub listens.
    pub local_port: u16,
    /// Optional `ED25519-V3:<base64>` private key returned by Tor if requested.
    pub private_key: Option<String>,
}

impl ProvisionedOnion {
    pub fn address(&self) -> String {
        format!("{}:{}", self.onion_hostname, self.virtual_port)
    }
}

/// Authentication method for the local Tor ControlPort.
#[derive(Debug, Clone)]
pub enum ControlAuth {
    None,
    Password(String),
    CookieHex(String),
}

/// Active Tor ControlPort connection. Keeping this stream alive keeps an ephemeral
/// `ADD_ONION` alive (Tor automatically tears down ephemeral services on close unless `Detach`).
pub struct TorControlClient {
    reader: BufReader<tokio::net::tcp::OwnedReadHalf>,
    writer: tokio::net::tcp::OwnedWriteHalf,
}

