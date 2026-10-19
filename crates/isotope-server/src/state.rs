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

pub struct ServerState {
    /// Active sessions keyed by cryptographic fingerprint `fp`.
    pub users: Arc<DashMap<String, UserSession>>,
    pub mailbox: Arc<Mailbox>,
    pub blacklist: Arc<Blacklist>,
    pub admins: Arc<Admins>,
    pub admin_rate_limit: Arc<DashMap<String, Instant>>,
    pub connection_attempts: Arc<DashMap<IpAddr, (u32, Instant)>>,
    /// Maps `file_id -> (offerer_fp, group)` so requests & chunks stay scoped.
    pub file_offers: Arc<DashMap<u32, (String, String)>>,
    /// Maps `file_id -> set of requester fps` so `FileChunk` is unicast only to active downloaders.
    pub file_downloaders: Arc<DashMap<u32, HashSet<String>>>,
    /// Monotonic canonical message ID generator for accurate ReadReceipts and Reactions.
    pub next_message_id: Arc<AtomicU64>,
    /// Public PQXDH PreKey Bundle directory keyed by username.
    pub prekey_bundles: Arc<DashMap<String, PreKeyBundle>>,
    /// Ristretto255 ring public keys keyed by user fingerprint `fp`.
    pub ring_keys: Arc<DashMap<String, [u8; 32]>>,
    /// Multi-channel subscriptions: `channel_name -> set of subscribed fps`.
    pub channel_members: Arc<DashMap<String, HashSet<String>>>,
    /// Maps canonical DM `message_id -> sender_fp` so DM read receipts reach the sender reliably.
    pub dm_senders: Arc<DashMap<u64, String>>,
    /// Zero-knowledge telemetry counters (opaque ciphertext counts — never plaintext!).
    pub e2ee_frames_routed: Arc<AtomicU64>,
    pub anon_frames_routed: Arc<AtomicU64>,
    pub total_frames_routed: Arc<AtomicU64>,
    pub started_at: Instant,
    /// Live ring buffer of server operations events for the Server TUI Dashboard.
    pub event_log: Arc<Mutex<VecDeque<ServerLogEntry>>>,
}

