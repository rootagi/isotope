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

/// Sample next inter-arrival delay from an exponential (Poisson) distribution with mean `mean_ms`.
pub fn sample_cover_delay(mean_ms: u64) -> Duration {
    let u: f64 = OsRng.gen_range(0.0001..1.0);
    let delay_ms = (-(mean_ms.max(250) as f64) * u.ln()).clamp(200.0, (mean_ms * 6) as f64);
    Duration::from_millis(delay_ms as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_roundtrips_and_hides_size() {
        let a = pad_to_bucket(b"hi");
        let b = pad_to_bucket(b"this is a slightly longer secret message");
        assert_eq!(a.len(), 512);
        assert_eq!(b.len(), 512);
        assert_eq!(unpad_bucket(&a).unwrap(), b"hi");
        assert_eq!(
            unpad_bucket(&b).unwrap(),
            b"this is a slightly longer secret message"
        );
    }
}
