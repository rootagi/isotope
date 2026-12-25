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

impl ServerState {
    pub fn new(blacklist: Blacklist, admins: Admins) -> Self {
        Self {
            users: Arc::new(DashMap::new()),
            mailbox: Arc::new(DashMap::new()),
            blacklist: Arc::new(blacklist),
            admins: Arc::new(admins),
            admin_rate_limit: Arc::new(DashMap::new()),
            connection_attempts: Arc::new(DashMap::new()),
            file_offers: Arc::new(DashMap::new()),
            file_downloaders: Arc::new(DashMap::new()),
            next_message_id: Arc::new(AtomicU64::new(1)),
            prekey_bundles: Arc::new(DashMap::new()),
            ring_keys: Arc::new(DashMap::new()),
            channel_members: Arc::new(DashMap::new()),
            dm_senders: Arc::new(DashMap::new()),
            e2ee_frames_routed: Arc::new(AtomicU64::new(0)),
            anon_frames_routed: Arc::new(AtomicU64::new(0)),
            total_frames_routed: Arc::new(AtomicU64::new(0)),
            started_at: Instant::now(),
            event_log: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_SERVER_LOG_ENTRIES))),
        }
    }

    pub fn push_log(&self, icon: &str, level: &str, detail: String) {
        if let Ok(mut log) = self.event_log.lock() {
            if log.len() >= MAX_SERVER_LOG_ENTRIES {
                log.pop_front();
            }
            log.push_back(ServerLogEntry {
                timestamp: chrono::Utc::now(),
                icon: icon.to_string(),
                level: level.to_string(),
                detail,
            });
        }
    }

    /// Subscribe a fingerprint to a `#channel` (in addition to its primary group).
    pub fn subscribe_channel(&self, channel: &str, fp: &str) {
        self.channel_members
            .entry(channel.to_string())
            .or_default()
            .insert(fp.to_string());
    }

    /// Unsubscribe a fingerprint from a `#channel`.
    pub fn unsubscribe_channel(&self, channel: &str, fp: &str) {
        if let Some(mut set) = self.channel_members.get_mut(channel) {
            set.remove(fp);
        }
    }

    /// Remove a disconnecting user from all secondary channel subscriptions.
    /// Returns the list of secondary channels the user was removed from.
    pub fn unsubscribe_all(&self, fp: &str) -> Vec<String> {
        let mut left = Vec::new();
        for mut entry in self.channel_members.iter_mut() {
            if entry.value_mut().remove(fp) {
                left.push(entry.key().clone());
            }
        }
        self.ring_keys.remove(fp);
        left
    }

    /// Returns true if `fp` belongs to `channel` (either as primary group or subscribed channel).
    pub fn is_in_channel(&self, channel: &str, fp: &str) -> bool {
        if self.users.get(fp).is_some_and(|u| u.group == channel) {
            return true;
        }
        self.channel_members
            .get(channel)
            .is_some_and(|s| s.contains(fp))
    }

    /// Record the sender fingerprint for a canonical DM `message_id` (bounded to avoid unbounded growth).
    pub fn record_dm_sender(&self, message_id: u64, sender_fp: String) {
        if self.dm_senders.len() >= 10_000 {
            self.dm_senders.clear();
        }
        self.dm_senders.insert(message_id, sender_fp);
    }

    /// Broadcast the sorted list of active member usernames in `channel` to all members of `channel`.
    pub fn broadcast_channel_members(&self, channel: &str) {
        let mut members: Vec<String> = self
            .users
            .iter()
            .filter(|r| {
                r.value().group == channel
                    || self
                        .channel_members
                        .get(channel)
                        .is_some_and(|s| s.contains(r.key()))
            })
            .map(|r| r.value().username.clone())
            .collect();
        members.sort_by(|a, b| {
            a.to_lowercase()
                .cmp(&b.to_lowercase())
                .then_with(|| a.cmp(b))
        });
        members.dedup();
        self.send_to_channel(
            channel,
            WireMessage::ChannelMembers {
                channel: channel.to_string(),
                members,
            },
            None,
        );
    }

    /// Broadcast an opaque frame to all members of `channel` (either primary `group` or subscribed).
    pub fn send_to_channel(&self, channel: &str, msg: WireMessage, exclude_fp: Option<&str>) {
        let mut target_fps: HashSet<String> = self
            .users
            .iter()
            .filter(|r| r.value().group == channel)
            .map(|r| r.key().clone())
            .collect();
        if let Some(subs) = self.channel_members.get(channel) {
            for fp in subs.value().iter() {
                target_fps.insert(fp.clone());
            }
        }
        for fp in target_fps {
            if exclude_fp.is_some_and(|ex| ex == fp) {
                continue;
            }
            if let Some(sess) = self.users.get(&fp) {
                let _ = sess.tx.try_send(ClientOut::Message(msg.clone()));
            }
        }
    }

    /// Broadcast current Ristretto255 ring public keys of all members in `channel`.
    pub fn broadcast_ring_roster(&self, channel: &str) {
        let mut keys = Vec::new();
        for entry in self.users.iter() {
            let in_chan = entry.value().group == channel
                || self
                    .channel_members
                    .get(channel)
                    .is_some_and(|s| s.contains(entry.key()));
            if in_chan {
                if let Some(rk) = self.ring_keys.get(entry.key()) {
                    keys.push(*rk.value());
                }
            }
        }
        self.send_to_channel(
            channel,
            WireMessage::RingRoster {
                channel: channel.to_string(),
                keys,
            },
            None,
        );
    }

    pub fn alloc_msg_id(&self) -> u64 {
        self.next_message_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Broadcast a message to all users in `group`, optionally excluding `exclude_fp`.
    pub fn send_to_group(&self, group: &str, msg: WireMessage, exclude_fp: Option<&str>) {
        let targets: Vec<mpsc::Sender<ClientOut>> = self
            .users
            .iter()
            .filter(|r| {
                r.value().group == group && exclude_fp.map_or(true, |ex| r.key().as_str() != ex)
            })
            .map(|r| r.value().tx.clone())
            .collect();

        for tx in targets {
            let _ = tx.try_send(ClientOut::Message(msg.clone()));
        }
    }

    /// Send fresh per-user peer lists to everyone in `group`.
    pub fn broadcast_peer_list(&self, group: &str) {
        let members: Vec<(String, String, mpsc::Sender<ClientOut>)> = self
            .users
            .iter()
            .filter(|r| r.value().group == group)
            .map(|r| {
                (
                    r.key().clone(),
                    r.value().username.clone(),
                    r.value().tx.clone(),
                )
            })
            .collect();

        for (fp, _, tx) in &members {
            let mut peers: Vec<String> = members
                .iter()
                .filter(|(other_fp, _, _)| other_fp != fp)
                .map(|(_, name, _)| name.clone())
                .collect();
            peers.sort_by(|a, b| {
                a.to_lowercase()
                    .cmp(&b.to_lowercase())
                    .then_with(|| a.cmp(b))
            });
            let _ = tx.try_send(ClientOut::Message(WireMessage::PeerList { peers }));
        }
    }

    /// Unicast a message to a connected user by username. Returns true if delivered.
    pub fn send_to_username(&self, username: &str, msg: WireMessage) -> bool {
        let target = self
            .users
            .iter()
            .find(|r| r.value().username == username)
            .map(|r| r.value().tx.clone());
        if let Some(tx) = target {
            tx.try_send(ClientOut::Message(msg)).is_ok()
        } else {
            false
        }
    }

    /// Unicast a message to a connected user by fingerprint. Returns true if queued.
    pub fn send_to_fp(&self, fp: &str, out: ClientOut) -> bool {
        if let Some(session) = self.users.get(fp) {
            session.tx.try_send(out).is_ok()
        } else {
            false
        }
    }

    /// Total queued messages across all offline mailboxes.
    pub fn total_mailbox_count(&self) -> usize {
        self.mailbox.iter().map(|e| e.value().len()).sum()
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct DiskState {
    pub blacklist: Vec<(String, String)>,
    pub admins: Vec<(String, bool)>,
}

pub async fn load_disk_state() -> DiskState {
    tokio::task::spawn_blocking(|| {
        if let Ok(file) = File::open("server_state.json") {
            let reader = std::io::BufReader::new(file);
            serde_json::from_reader(reader).unwrap_or_default()
        } else {
            DiskState::default()
        }
    })
    .await
    .unwrap_or_default()
}

/// Atomically persists server state via temp file + rename.
pub async fn save_disk_state(state: &ServerState) {
    let disk_state = DiskState {
        blacklist: state
            .blacklist
            .iter()
            .map(|r| (r.key().clone(), r.value().clone()))
            .collect(),
        admins: state
            .admins
            .iter()
            .map(|r| (r.key().clone(), *r.value()))
            .collect(),
    };
    let _ = tokio::task::spawn_blocking(move || {
        let tmp_path = "server_state.json.tmp";
        if let Ok(file) = File::create(tmp_path) {
            let mut writer = std::io::BufWriter::new(file);
            if serde_json::to_writer_pretty(&mut writer, &disk_state).is_ok() {
                if let Ok(file) = writer.into_inner() {
                    let _ = file.sync_all();
                    let _ = std::fs::rename(tmp_path, "server_state.json");
                }
            }
        }
    })
    .await;
}
