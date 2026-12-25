use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use isotope_crypto::PLAINTEXT_SIZE;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha12Rng;
use serde::{Deserialize, Serialize};

pub const PROTOCOL_MAJOR: u8 = 0;
pub const PROTOCOL_MINOR: u8 = 1;

#[derive(Serialize, Deserialize)]
pub struct IsotopePacket {
    pub payload: Vec<u8>,
    pub nonce: [u8; 32],
    pub padding: Vec<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum SignalType {
    Duress,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum WireMessage {
    Version {
        major: u8,
        minor: u8,
    },
    Signal(SignalType),
    /// Server-stamped emergency broadcast emitted when a group member triggers panic/dead-man switch.
    DuressAlert {
        sender: String,
        group: String,
    },
    Heartbeat,
    /// T1: Cover Traffic - dummy packets to mask real traffic timing.
    Dummy {
        noise: Vec<u8>,
    },

    Join {
        username: String,
        did: String,
        group: String,
    },
    PeerList {
        peers: Vec<String>,
    },

    Chat {
        id: u64,
        channel: String,
        sender: String,
        content: String,
        timestamp: DateTime<Utc>,
        ttl: Option<u64>,
    },
    System {
        content: String,
    },
    PQInit {
        public_key: Vec<u8>,
    },
    PQFinish {
        ciphertext: Vec<u8>,
    },
    /// C2: PQ Key Rotation — TLS 1.3-style 3-way full-duplex ratchet (race-free over TCP).
    PQRekey {
        public_key: Vec<u8>,
    },
    PQRekeyFinish {
        ciphertext: Vec<u8>,
    },
    PQRekeyAck,
    FileOffer {
        sender: String,
        file_name: String,
        file_size: u64,
        id: u32,
        blake3_hash: [u8; 32],
    },
    FileRequest {
        receiver: String,
        file_id: u32,
    },
    FileChunk {
        file_id: u32,
        chunk_index: u32,
        total_chunks: u32,
        data: Vec<u8>,
    },
    AdminCommand {
        command: String,
        target: String,
    },
    DirectMessage {
        id: u64,
        sender: String,
        target: String,
        content: String,
        timestamp: DateTime<Utc>,
        ttl: Option<u64>,
    },
    VoicePacket {
        data: Vec<u8>,
    },

    /// B1: Message Reactions & Emojis (references WireMessage::Chat/DirectMessage `id`)
    Reaction {
        message_id: u64,
        emoji: String,
        sender: String,
    },

    /// B2: Typing Indicators
    Typing {
        user: String,
        is_typing: bool,
    },

    /// B3: Read Receipts (references WireMessage::Chat/DirectMessage `id`)
    ReadReceipt {
        message_id: u64,
        reader: String,
    },

    // --- ISOTOPE v0.1.0 Zero-Knowledge E2EE, Multi-Channel & Ring-Signed Anon ---
    /// Publish signed PQXDH PreKey Bundle to Hub's untrusted directory.
    PreKeyBundlePublish {
        bundle: isotope_crypto::PreKeyBundle,
    },
    /// Request a peer's PreKey Bundle to initiate an E2EE Double Ratchet DM.
    PreKeyBundleRequest {
        target: String,
    },
    /// Hub response returning peer's signed PreKey Bundle (or None if not published).
    PreKeyBundleResponse {
        target: String,
        bundle: Option<isotope_crypto::PreKeyBundle>,
    },
    /// Opaque end-to-end encrypted Direct Message (Hub sees zero plaintext!).
    E2eeDirectMessage {
        id: u64,
        sender: String,
        target: String,
        envelope: isotope_crypto::RatchetEnvelope,
        timestamp: DateTime<Utc>,
        ttl: Option<u64>,
    },
    /// Pairwise Double-Ratchet-wrapped SenderKey distribution for a `#channel`.
    SenderKeyDistribute {
        sender: String,
        target: String,
        channel: String,
        envelope: isotope_crypto::RatchetEnvelope,
    },
    /// Opaque Sender-Key-encrypted `#channel` message (Hub sees zero plaintext!).
    E2eeChannelMessage {
        id: u64,
        channel: String,
        msg: isotope_crypto::SenderKeyMessage,
        reply_to: Option<u64>,
        timestamp: DateTime<Utc>,
    },
    /// Publish user's Ristretto255 ring public key for `/anon` group ring signatures.
    RingKeyPublish {
        ring_pk: [u8; 32],
    },
    /// Hub broadcasts active channel members' Ristretto255 public keys for building anonymity rings.
    RingRoster {
        channel: String,
        keys: Vec<[u8; 32]>,
    },
    /// Zero-knowledge Ristretto255 SAG ring-signed anonymous message (`/anon`).
    AnonRingMessage {
        id: u64,
        channel: String,
        payload: Vec<u8>,
        ring_keys: Vec<[u8; 32]>,
        signature: Vec<u8>,
        timestamp: DateTime<Utc>,
    },
    /// Join an additional `#channel` on the same authenticated Tor session.
    ChannelSubscribe {
        channel: String,
    },
    /// Leave a secondary `#channel`.
    ChannelUnsubscribe {
        channel: String,
    },
    /// Edit a previously sent message (or E2EE replacement ciphertext).
    MessageEdit {
        message_id: u64,
        channel: String,
        sender: String,
        new_content: String,
    },
    /// Retract / delete a message across channel peers.
    MessageRetract {
        message_id: u64,
        channel: String,
        sender: String,
    },
    /// Pin or unpin a message in a `#channel`.
    MessagePin {
        message_id: u64,
        channel: String,
        pinned_by: String,
        pinned: bool,
    },
    /// Server-assigned canonical message ID confirmation for an outbound DirectMessage
    /// so sender read receipts (`✓✓`) match cleanly.
    DirectMessageAck {
        local_id: u64,
        message_id: u64,
    },
    /// Per-channel sorted member list for accurate per-channel peer counts.
    ChannelMembers {
        channel: String,
        members: Vec<String>,
    },
}

impl IsotopePacket {
    pub fn new(payload: &[u8]) -> Result<Self> {
        let mut rng = ChaCha12Rng::from_entropy();
        let overhead = 64;

        if payload.len() + overhead > PLAINTEXT_SIZE {
            bail!("Payload too large for constant-rate packet");
        }

        let padding_len = PLAINTEXT_SIZE - (payload.len() + overhead);

        Ok(Self {
            payload: payload.to_vec(),
            nonce: rng.gen(),
            padding: (0..padding_len).map(|_| rng.gen()).collect(),
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut data = bincode::serialize(self)?;
        if data.len() < PLAINTEXT_SIZE {
            data.resize(PLAINTEXT_SIZE, 0);
        } else if data.len() > PLAINTEXT_SIZE {
            bail!(
                "Serialized packet exceeds PLAINTEXT_SIZE limit ({} > {})",
                data.len(),
                PLAINTEXT_SIZE
            );
        }
        Ok(data)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        Ok(bincode::deserialize(data)?)
    }
}

pub struct HttpWrapper;

impl HttpWrapper {
    /// Wraps data in a fake HTTP POST request (Client -> Server)
    pub fn wrap_request(data: &[u8]) -> Vec<u8> {
        let headers = format!(
            "POST /api/v1/analytics/report HTTP/1.1\r\n\
             Host: analytics.google.com\r\n\
             User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36\r\n\
             Content-Type: application/octet-stream\r\n\
             Content-Length: {}\r\n\
             Connection: keep-alive\r\n\
             \r\n",
            data.len()
        );
        let mut packet = headers.into_bytes();
        packet.extend_from_slice(data);
        packet
    }

    /// Wraps data in a fake HTTP 200 OK response (Server -> Client)
    pub fn wrap_response(data: &[u8]) -> Vec<u8> {
        let headers = format!(
            "HTTP/1.1 200 OK\r\n\
             Server: gws\r\n\
             Date: {}\r\n\
             Content-Type: application/octet-stream\r\n\
             Content-Length: {}\r\n\
             Connection: keep-alive\r\n\
             \r\n",
            Utc::now().to_rfc2822(),
            data.len()
        );
        let mut packet = headers.into_bytes();
        packet.extend_from_slice(data);
        packet
    }
}
