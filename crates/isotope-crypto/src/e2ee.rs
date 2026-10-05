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

