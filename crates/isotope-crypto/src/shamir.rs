//! Constant-time Shamir Secret Sharing over GF(256) (AES irreducible polynomial 0x11B).
//!
//! Splits any 32-byte identity seed or Vault master key into `N` human-readable,
//! BLAKE3-checksummed recovery shards such that any `M` shards reconstruct the exact
//! secret while `M - 1` shards leak zero information (information-theoretic security).

use anyhow::{bail, Result};
use rand::{rngs::OsRng, RngCore};
use zeroize::Zeroize;

/// Human-readable recovery shard with header metadata and 4-byte BLAKE3 integrity tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryShard {
    pub index: u8,
    pub threshold: u8,
    pub total: u8,
    pub data: Vec<u8>,
}

