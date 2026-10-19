use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;

use isotope_crypto::PreKeyBundle;
use isotope_protocol::WireMessage;

pub const MAX_MAILBOX_PER_USER: usize = 100;
pub const MAX_MAILBOX_TOTAL: usize = 5_000;
pub const CLIENT_CHANNEL_CAPACITY: usize = 512;
pub const MAX_SERVER_LOG_ENTRIES: usize = 500;

/// Structured event entry displayed in the Live Server Operations TUI Dashboard.
#[derive(Debug, Clone)]
pub struct ServerLogEntry {
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub icon: String,
    pub level: String,
    pub detail: String,
}

/// Outbound command for an individual connected client's writer task.
#[derive(Debug, Clone)]
pub enum ClientOut {
    Message(WireMessage),
    /// Send `PQRekeyFinish { ciphertext }` under the current TX key, then immediately
    /// ratchet ONLY the server's TX key to `shared_secret`.
    RekeyFinish {
        ciphertext: Vec<u8>,
        shared_secret: Vec<u8>,
    },
    /// Send a final message (e.g., kick notice) and close the connection.
    Kick(WireMessage),
}

pub struct UserSession {
    pub username: String,
    pub group: String,
    pub fp: String,
    pub tx: mpsc::Sender<ClientOut>,
}

pub struct StoredMessage {
    pub msg: WireMessage,
    pub expires_at: Option<Instant>,
}

pub type Mailbox = DashMap<String, Vec<StoredMessage>>;
/// Keyed by cryptographic fingerprint `fp` (or legacy username string) -> ban reason.
pub type Blacklist = DashMap<String, String>;
pub type Admins = DashMap<String, bool>;

