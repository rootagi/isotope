use snow::{TransportState, HandshakeState};
use zeroize::Zeroize;
use anyhow::{Result, bail};
use blake3::Hasher;
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, aead::{Aead, KeyInit}};
use crate::defaults::{WIRE_PACKET_SIZE, PQ_TAG_SIZE};

pub struct NoiseSession {
    pub transport: TransportState,
    pub buf: Vec<u8>,
    pub pq_tx_cipher: Option<ChaCha20Poly1305>,
    pub pq_rx_cipher: Option<ChaCha20Poly1305>,
    pub pq_send_nonce: u64,
    pub pq_recv_nonce: u64,
    pub message_count: u64,
    pub session_start: std::time::Instant,
    pub rekey_epoch: u64,
    handshake_hash: Vec<u8>,
    pq_tx_chain: [u8; 32],
    pq_rx_chain: [u8; 32],
    pq_tx_epoch: u64,
    pq_rx_epoch: u64,
}

pub const REKEY_MESSAGE_THRESHOLD: u64 = 100;
pub const REKEY_TIME_THRESHOLD_SECS: u64 = 300;

