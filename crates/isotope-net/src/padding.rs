//! Traffic-analysis resistance: fixed-bucket payload padding & Poisson cover-traffic pacing.

use rand::rngs::OsRng;
use rand::{Rng, RngCore};
use tokio::time::Duration;

/// Fixed bucket boundaries (bytes) so wire envelopes hide exact plaintext message lengths.
pub const PAD_BUCKETS: [usize; 3] = [512, 2048, 3968];

/// Pad `payload` into the smallest bucket in `PAD_BUCKETS` (`[u32 len || payload || CSPRNG pad]`).
pub fn pad_to_bucket(payload: &[u8]) -> Vec<u8> {
    let needed = payload.len() + 4;
    let target = PAD_BUCKETS
        .iter()
        .copied()
        .find(|&b| b >= needed)
        .unwrap_or(needed);
    let mut out = vec![0u8; target];
    out[..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out[4..4 + payload.len()].copy_from_slice(payload);
    if target > 4 + payload.len() {
        OsRng.fill_bytes(&mut out[4 + payload.len()..]);
    }
    out
}

/// Remove fixed-bucket padding and recover the original payload.
pub fn unpad_bucket(padded: &[u8]) -> Option<&[u8]> {
    if padded.len() < 4 {
        return None;
    }
    let len = u32::from_be_bytes([padded[0], padded[1], padded[2], padded[3]]) as usize;
    if 4 + len > padded.len() {
        return None;
    }
    Some(&padded[4..4 + len])
}

