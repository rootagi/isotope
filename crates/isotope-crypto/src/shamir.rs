//! Constant-time Shamir Secret Sharing over GF(256) (AES irreducible polynomial 0x11B).
//!
//! Splits any 32-byte identity seed or Vault master key into `N` human-readable,
//! BLAKE3-checksummed recovery shards such that any `M` shards reconstruct the exact
//! secret while `M - 1` shards leak zero information (information-theoretic security).

use anyhow::{bail, Result};
use rand::{rngs::OsRng, RngCore};
use zeroize::Zeroize;

