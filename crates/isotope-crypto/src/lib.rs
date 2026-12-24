//! # isotope-crypto
//!
//! Core cryptographic primitives for ISOTOPE v0.1.0:
//! - Noise_XX_25519_ChaChaPoly_BLAKE2b + Kyber-1024 hybrid transport ratcheting
//! - Identity & Argon2id key derivation with zeroization
//! - Ristretto255 SAG ring signatures
//! - Anomaly / behavioral telemetry detection
//! - Software HSM provider interface

pub mod anomaly;
pub mod config;
pub mod defaults;
pub mod e2ee;
pub mod error;
pub mod hsm;
pub mod identity;
pub mod keys;
pub mod noise;
pub mod ring_sig;
pub mod safety;
pub mod shamir;

pub use anomaly::{AnomalyType, BehaviorProfile};
pub use config::{Config, CryptoConfig, NetworkConfig, UiConfig};
pub use defaults::*;
pub use e2ee::{
    ChannelSenderKey, DoubleRatchetSession, E2eeIdentity, PeerSenderKeyState, PqxdhInit,
    PreKeyBundle, RatchetEnvelope, RatchetHeader, SenderKeyDistribution, SenderKeyMessage,
};
pub use error::CryptoError;
pub use hsm::{HsmProvider, SoftwareHsm};
pub use identity::Identity;
pub use keys::{derive_key, derive_nonce, validate_password, ZeroizableKeypair};
pub use noise::{NoiseSession, REKEY_MESSAGE_THRESHOLD};
pub use ring_sig::{derive_ring_public_key, ring_sign, ring_verify, RingKeypair};
pub use safety::{PeerTrustRecord, SafetyNumber, TrustState, TrustStore};
pub use shamir::{combine_shards, split_secret, RecoveryShard};
