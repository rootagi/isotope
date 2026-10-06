//! Zero-Knowledge End-to-End Encryption (E2EE) Engine for ISOTOPE v6.0.
//!
//! Provides two real cryptographic protocols so the ISOTOPE Hub server NEVER sees plaintext:
//!
//! 1. **Hybrid PQXDH + Double Ratchet** (for Direct Messages):
//!    - Initial key agreement combines X25519 Signed PreKey + One-Time PreKey + Kyber-1024 KEM.
//!    - Ongoing messaging runs a full Signal-style Double Ratchet (DH ratchet + symmetric
//!      BLAKE3 KDF chains + skipped-message key store for out-of-order delivery) with
//!      ChaCha20-Poly1305 AEAD and header AAD binding.
//! 2. **Sender Keys + Epoch Rotation** (for `#channels`):
//!    - Each channel participant creates a signed `SenderKeyDistribution` (32-byte chain key +
//!      Ed25519 signing key + epoch) wrapped pairwise via Double Ratchet to channel peers.
//!    - Messages advance the symmetric chain key per message (forward secrecy) and carry an
//!      Ed25519 signature over `(channel, epoch, iter, ciphertext)` for sender authenticity.
//!    - On member kick/leave or `/rekey`, remaining members rotate to `epoch + 1`.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use pqcrypto_kyber::kyber1024;
use pqcrypto_traits::kem::{Ciphertext as KemCiphertext, PublicKey as KemPublicKey, SharedSecret};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::Zeroize;

const MAX_SKIPPED_KEYS: usize = 256;

/// Public prekey bundle published to the Zero-Knowledge Hub directory so peers can initiate
/// asynchronous hybrid PQXDH + Double Ratchet Direct Messages even while we are offline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreKeyBundle {
    pub handle: String,
    pub identity_verify_key: [u8; 32],
    pub signed_prekey_x25519: [u8; 32],
    pub signed_prekey_sig: Vec<u8>,
    pub kyber_pk: Vec<u8>,
    pub kyber_pk_sig: Vec<u8>,
    pub one_time_prekey: Option<[u8; 32]>,
}

/// Local long-term + medium-term E2EE key material held in memory / encrypted Vault.
pub struct E2eeIdentity {
    pub signing_key: SigningKey,
    pub signed_prekey_secret: X25519Secret,
    pub kyber_pk: kyber1024::PublicKey,
    pub kyber_sk: kyber1024::SecretKey,
    pub one_time_prekeys: HashMap<[u8; 32], X25519Secret>,
}

impl E2eeIdentity {
    /// Generate a fresh Ed25519 + X25519 SPK + Kyber-1024 + 8 One-Time PreKeys bundle.
    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        let signed_prekey_secret = X25519Secret::random_from_rng(OsRng);
        let (kyber_pk, kyber_sk) = kyber1024::keypair();
        let mut one_time_prekeys = HashMap::new();
        for _ in 0..8 {
            let sk = X25519Secret::random_from_rng(OsRng);
            let pk = X25519Public::from(&sk).to_bytes();
            one_time_prekeys.insert(pk, sk);
        }
        Self {
            signing_key,
            signed_prekey_secret,
            kyber_pk,
            kyber_sk,
            one_time_prekeys,
        }
    }

    pub fn verifying_key_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    /// Export a signed public `PreKeyBundle` safe to publish on an untrusted Hub.
    pub fn export_bundle(&self, handle: &str) -> PreKeyBundle {
        let spk_pub = X25519Public::from(&self.signed_prekey_secret).to_bytes();
        let spk_sig = self.signing_key.sign(&spk_pub).to_bytes().to_vec();
        let kpk_bytes = self.kyber_pk.as_bytes().to_vec();
        let kpk_sig = self.signing_key.sign(&kpk_bytes).to_bytes().to_vec();
        let opk = self.one_time_prekeys.keys().next().copied();

        PreKeyBundle {
            handle: handle.to_string(),
            identity_verify_key: self.verifying_key_bytes(),
            signed_prekey_x25519: spk_pub,
            signed_prekey_sig: spk_sig,
            kyber_pk: kpk_bytes,
            kyber_pk_sig: kpk_sig,
            one_time_prekey: opk,
        }
    }
}

impl PreKeyBundle {
    /// Verify Ed25519 signatures over both the X25519 Signed PreKey and Kyber-1024 PK.
    pub fn verify_signatures(&self) -> Result<()> {
        let vk = VerifyingKey::from_bytes(&self.identity_verify_key)
            .map_err(|_| anyhow!("Invalid Ed25519 identity key"))?;
        let spk_sig = Signature::from_slice(&self.signed_prekey_sig)
            .map_err(|_| anyhow!("Invalid SPK signature bytes"))?;
        vk.verify(&self.signed_prekey_x25519, &spk_sig)
            .map_err(|_| anyhow!("SPK signature verification failed"))?;
        let kpk_sig = Signature::from_slice(&self.kyber_pk_sig)
            .map_err(|_| anyhow!("Invalid Kyber PK signature bytes"))?;
        vk.verify(&self.kyber_pk, &kpk_sig)
            .map_err(|_| anyhow!("Kyber PK signature verification failed"))?;
        Ok(())
    }
}

/// Initial PQXDH handshake header attached to the first Double Ratchet message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqxdhInit {
    pub sender_ephemeral_x25519: [u8; 32],
    pub kyber_ciphertext: Vec<u8>,
    pub used_opk: Option<[u8; 32]>,
}

/// Per-message Double Ratchet header (authenticated via AEAD AAD).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatchetHeader {
    pub dh_pub: [u8; 32],
    pub prev_chain_len: u32,
    pub msg_num: u32,
}

/// Opaque end-to-end encrypted Direct Message envelope transmitted through the Hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatchetEnvelope {
    pub pqxdh: Option<PqxdhInit>,
    pub header: RatchetHeader,
    pub ciphertext: Vec<u8>,
}

/// Active Double Ratchet session state with a specific peer.
pub struct DoubleRatchetSession {
    root_key: [u8; 32],
    dh_self: X25519Secret,
    dh_remote: Option<[u8; 32]>,
    send_chain_key: Option<[u8; 32]>,
    recv_chain_key: Option<[u8; 32]>,
    send_num: u32,
    recv_num: u32,
    prev_send_len: u32,
    skipped: HashMap<([u8; 32], u32), [u8; 32]>,
    pending_pqxdh: Option<PqxdhInit>,
}

impl Drop for DoubleRatchetSession {
    fn drop(&mut self) {
        self.root_key.zeroize();
        if let Some(ref mut k) = self.send_chain_key {
            k.zeroize();
        }
        if let Some(ref mut k) = self.recv_chain_key {
            k.zeroize();
        }
        for (_, mut k) in self.skipped.drain() {
            k.zeroize();
        }
    }
}

