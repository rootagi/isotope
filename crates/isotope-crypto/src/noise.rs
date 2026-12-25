use crate::defaults::{PQ_TAG_SIZE, WIRE_PACKET_SIZE};
use anyhow::{bail, Result};
use blake3::Hasher;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use snow::{HandshakeState, TransportState};
use zeroize::Zeroize;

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

impl NoiseSession {
    pub fn new(handshake: HandshakeState) -> Result<Self> {
        let handshake_hash = handshake.get_handshake_hash().to_vec();
        let transport = handshake.into_transport_mode()?;
        Ok(Self {
            transport,
            buf: vec![0u8; 65535],
            pq_tx_cipher: None,
            pq_rx_cipher: None,
            pq_send_nonce: 0,
            pq_recv_nonce: 0,
            message_count: 0,
            session_start: std::time::Instant::now(),
            rekey_epoch: 0,
            handshake_hash,
            pq_tx_chain: [0u8; 32],
            pq_rx_chain: [0u8; 32],
            pq_tx_epoch: 0,
            pq_rx_epoch: 0,
        })
    }

    pub fn needs_rekey(&self) -> bool {
        self.pq_tx_cipher.is_some()
            && (self.message_count >= REKEY_MESSAGE_THRESHOLD
                || self.session_start.elapsed().as_secs() >= REKEY_TIME_THRESHOLD_SECS)
    }

    pub fn messages_until_rekey(&self) -> u64 {
        REKEY_MESSAGE_THRESHOLD.saturating_sub(self.message_count)
    }

    pub fn increment_message_count(&mut self) {
        self.message_count = self.message_count.saturating_add(1);
    }

    pub fn reset_rekey_state(&mut self) {
        self.message_count = 0;
        self.session_start = std::time::Instant::now();
    }

    /// Upgrade both TX and RX post-quantum keys simultaneously (used at initial handshake).
    pub fn upgrade_to_pq(&mut self, shared_secret: &[u8], is_initiator: bool) {
        self.upgrade_pq_tx(shared_secret, is_initiator);
        self.upgrade_pq_rx(shared_secret, is_initiator);
    }

    /// Ratchet ONLY the outbound TX PQ cipher (used for race-free full-duplex rekeying).
    pub fn upgrade_pq_tx(&mut self, shared_secret: &[u8], is_initiator: bool) {
        self.pq_tx_epoch = self.pq_tx_epoch.saturating_add(1);
        self.rekey_epoch = self.pq_tx_epoch.max(self.pq_rx_epoch);
        let epoch_bytes = self.pq_tx_epoch.to_be_bytes();

        let mut h_chain = Hasher::new();
        h_chain.update(b"ISOTOPE_PQ_CHAIN_V5");
        h_chain.update(&self.handshake_hash);
        h_chain.update(&self.pq_tx_chain);
        h_chain.update(shared_secret);
        h_chain.update(&epoch_bytes);
        self.pq_tx_chain
            .copy_from_slice(h_chain.finalize().as_bytes());

        let label = if is_initiator {
            b"ISOTOPE_PQ_INITIATOR_V5".as_slice()
        } else {
            b"ISOTOPE_PQ_RESPONDER_V5".as_slice()
        };
        let mut h_key = Hasher::new();
        h_key.update(label);
        h_key.update(&self.pq_tx_chain);
        h_key.update(&epoch_bytes);
        let mut key_bytes = *h_key.finalize().as_bytes();

        self.pq_tx_cipher = Some(ChaCha20Poly1305::new(Key::from_slice(&key_bytes)));
        key_bytes.zeroize();
        self.pq_send_nonce = 0;
        self.reset_rekey_state();
    }

    /// Ratchet ONLY the inbound RX PQ cipher (used for race-free full-duplex rekeying).
    pub fn upgrade_pq_rx(&mut self, shared_secret: &[u8], is_initiator: bool) {
        self.pq_rx_epoch = self.pq_rx_epoch.saturating_add(1);
        self.rekey_epoch = self.pq_tx_epoch.max(self.pq_rx_epoch);
        let epoch_bytes = self.pq_rx_epoch.to_be_bytes();

        let mut h_chain = Hasher::new();
        h_chain.update(b"ISOTOPE_PQ_CHAIN_V5");
        h_chain.update(&self.handshake_hash);
        h_chain.update(&self.pq_rx_chain);
        h_chain.update(shared_secret);
        h_chain.update(&epoch_bytes);
        self.pq_rx_chain
            .copy_from_slice(h_chain.finalize().as_bytes());

        let label = if is_initiator {
            b"ISOTOPE_PQ_RESPONDER_V5".as_slice()
        } else {
            b"ISOTOPE_PQ_INITIATOR_V5".as_slice()
        };
        let mut h_key = Hasher::new();
        h_key.update(label);
        h_key.update(&self.pq_rx_chain);
        h_key.update(&epoch_bytes);
        let mut key_bytes = *h_key.finalize().as_bytes();

        self.pq_rx_cipher = Some(ChaCha20Poly1305::new(Key::from_slice(&key_bytes)));
        key_bytes.zeroize();
        self.pq_recv_nonce = 0;
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        let len = self.transport.read_message(ciphertext, &mut self.buf)?;
        let noise_plain = self.buf[..len].to_vec();

        if let Some(cipher) = &self.pq_rx_cipher {
            let mut nonce_bytes = [0u8; 12];
            nonce_bytes[4..].copy_from_slice(&self.pq_recv_nonce.to_be_bytes());
            let nonce = Nonce::from_slice(&nonce_bytes);

            // Decrypt BEFORE incrementing nonce so a failed/corrupted packet cannot desync the counter.
            let inner_plain = cipher
                .decrypt(nonce, noise_plain.as_ref())
                .map_err(|_| anyhow::anyhow!("PQ Decryption Failed"))?;

            self.pq_recv_nonce = self
                .pq_recv_nonce
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("PQ receive nonce overflow — rekey required"))?;
            self.increment_message_count();

            Ok(inner_plain)
        } else {
            if noise_plain.len() < PQ_TAG_SIZE {
                bail!("Packet too short to contain padding");
            }
            let real_len = noise_plain.len() - PQ_TAG_SIZE;
            Ok(noise_plain[..real_len].to_vec())
        }
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let data_to_send = if let Some(cipher) = &self.pq_tx_cipher {
            let mut nonce_bytes = [0u8; 12];
            nonce_bytes[4..].copy_from_slice(&self.pq_send_nonce.to_be_bytes());
            let nonce = Nonce::from_slice(&nonce_bytes);

            let ct = cipher
                .encrypt(nonce, plaintext)
                .map_err(|_| anyhow::anyhow!("PQ Encryption Failed"))?;

            self.pq_send_nonce = self
                .pq_send_nonce
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("PQ send nonce overflow — rekey required"))?;
            self.increment_message_count();
            ct
        } else {
            let mut padded = plaintext.to_vec();
            padded.resize(plaintext.len() + PQ_TAG_SIZE, 0);
            padded
        };

        let len = self.transport.write_message(&data_to_send, &mut self.buf)?;

        if len != WIRE_PACKET_SIZE {
            bail!("Encryption failed to produce fixed-size packet");
        }
        Ok(self.buf[..len].to_vec())
    }
}

impl Drop for NoiseSession {
    fn drop(&mut self) {
        self.buf.zeroize();
        self.handshake_hash.zeroize();
        self.pq_tx_chain.zeroize();
        self.pq_rx_chain.zeroize();
        self.pq_send_nonce = 0;
        self.pq_recv_nonce = 0;
        self.pq_tx_cipher = None;
        self.pq_rx_cipher = None;
    }
}
