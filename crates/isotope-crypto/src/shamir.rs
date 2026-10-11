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

impl RecoveryShard {
    /// Encode as a compact checksummed string: `ISO-<idx>OF<total>-T<thresh>-<hex>-<chk8>`.
    pub fn encode(&self) -> String {
        let mut payload = Vec::with_capacity(3 + self.data.len());
        payload.push(self.index);
        payload.push(self.threshold);
        payload.push(self.total);
        payload.extend_from_slice(&self.data);
        let tag = blake3::hash(&payload);
        let chk = hex::encode(&tag.as_bytes()[..4]);
        format!(
            "ISO-{:02}OF{:02}-T{:02}-{}-{}",
            self.index,
            self.total,
            self.threshold,
            hex::encode(&self.data).to_uppercase(),
            chk.to_uppercase()
        )
    }

    /// Parse and verify integrity checksum of an encoded shard string.
    pub fn decode(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() != 5 || !parts[0].eq_ignore_ascii_case("ISO") {
            bail!("Invalid shard format (expected ISO-XXOFYY-TMM-HEX-CHK)");
        }
        let (idx_s, tot_s) = parts[1]
            .split_once("OF")
            .or_else(|| parts[1].split_once("of"))
            .ok_or_else(|| anyhow::anyhow!("Missing OF delimiter in shard header"))?;
        let index: u8 = idx_s.parse()?;
        let total: u8 = tot_s.parse()?;
        let thresh_s = parts[2]
            .strip_prefix('T')
            .or_else(|| parts[2].strip_prefix('t'))
            .ok_or_else(|| anyhow::anyhow!("Missing threshold prefix T"))?;
        let threshold: u8 = thresh_s.parse()?;
        let data = hex::decode(parts[3])?;
        let chk_bytes = hex::decode(parts[4])?;
        if chk_bytes.len() != 4 {
            bail!("Invalid checksum length");
        }
        if index == 0 || threshold < 2 || total < threshold {
            bail!("Invalid shard parameters (idx={index}, threshold={threshold}, total={total})");
        }

        let mut payload = Vec::with_capacity(3 + data.len());
        payload.push(index);
        payload.push(threshold);
        payload.push(total);
        payload.extend_from_slice(&data);
        let expected = blake3::hash(&payload);
        if subtle::ConstantTimeEq::ct_eq(&expected.as_bytes()[..4], chk_bytes.as_slice()).unwrap_u8()
            != 1
        {
            bail!("Shard checksum mismatch — possible transcription error");
        }

        Ok(Self {
            index,
            threshold,
            total,
            data,
        })
    }
}

impl Drop for RecoveryShard {
    fn drop(&mut self) {
        self.data.zeroize();
    }
}

/// Constant-time GF(256) multiplication with AES polynomial `x^8 + x^4 + x^3 + x + 1` (`0x1b`).
#[inline]
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p: u8 = 0;
    for _ in 0..8 {
        let mask = 0u8.wrapping_sub(b & 1);
        p ^= a & mask;
        let hi_bit = 0u8.wrapping_sub((a >> 7) & 1);
        a = (a << 1) ^ (0x1b & hi_bit);
        b >>= 1;
    }
    p
}

/// Constant-time GF(256) multiplicative inverse via Fermat's Little Theorem (`a^254`).
#[inline]
fn gf_inv(a: u8) -> u8 {
    debug_assert_ne!(a, 0);
    // a^254 = a^(2+4+8+16+32+64+128)
    let mut sq = gf_mul(a, a); // a^2
    let mut res = sq;
    for _ in 0..6 {
        sq = gf_mul(sq, sq);
        res = gf_mul(res, sq);
    }
    res
}

/// Split `secret` into `total` shares with reconstruction threshold `threshold` (`2 <= M <= N <= 255`).
pub fn split_secret(secret: &[u8], threshold: u8, total: u8) -> Result<Vec<RecoveryShard>> {
    if secret.is_empty() {
        bail!("Cannot split empty secret");
    }
    if threshold < 2 {
        bail!("Shamir threshold must be at least 2");
    }
    if total < threshold {
        bail!("Total shards ({total}) must be >= threshold ({threshold})");
    }

    let mut coeffs = vec![0u8; threshold as usize];
    let mut shares: Vec<Vec<u8>> = (0..total).map(|_| Vec::with_capacity(secret.len())).collect();

    for &byte in secret {
        coeffs[0] = byte;
        OsRng.fill_bytes(&mut coeffs[1..]);

        for x in 1..=total {
            // Horner's method evaluation at x in GF(256)
            let mut acc = 0u8;
            for &c in coeffs.iter().rev() {
                acc = gf_mul(acc, x) ^ c;
            }
            shares[(x - 1) as usize].push(acc);
        }
    }
    coeffs.zeroize();

    Ok(shares
        .into_iter()
        .enumerate()
        .map(|(i, data)| RecoveryShard {
            index: (i + 1) as u8,
            threshold,
            total,
            data,
        })
        .collect())
}

/// Reconstruct the original secret from at least `threshold` distinct valid shards using
/// Lagrange interpolation at `x = 0` over GF(256).
pub fn combine_shards(shards: &[RecoveryShard]) -> Result<Vec<u8>> {
    if shards.is_empty() {
        bail!("No shards provided");
    }
    let threshold = shards[0].threshold as usize;
    let len = shards[0].data.len();
    if shards.len() < threshold {
        bail!(
            "Insufficient shards: got {}, need at least {}",
            shards.len(),
            threshold
        );
    }

    // Deduplicate and verify consistent lengths & indices
    let mut seen = [false; 256];
    let mut used = Vec::with_capacity(threshold);
    for s in shards {
        if s.data.len() != len {
            bail!("Inconsistent shard lengths");
        }
        if s.index == 0 {
            bail!("Invalid shard index 0");
        }
        if !seen[s.index as usize] {
            seen[s.index as usize] = true;
            used.push(s);
            if used.len() == threshold {
                break;
            }
        }
    }
    if used.len() < threshold {
        bail!(
            "Insufficient distinct shards: got {}, need {}",
            used.len(),
            threshold
        );
    }

    // Precompute Lagrange basis coefficients L_i(0) for each chosen shard i
    let mut lagrange = vec![0u8; threshold];
    for i in 0..threshold {
        let xi = used[i].index;
        let mut num = 1u8;
        let mut den = 1u8;
        for j in 0..threshold {
            if i == j {
                continue;
            }
            let xj = used[j].index;
            // In GF(2^8), 0 - xj == xj and xi - xj == xi ^ xj
            num = gf_mul(num, xj);
            den = gf_mul(den, xi ^ xj);
        }
        lagrange[i] = gf_mul(num, gf_inv(den));
    }

    let mut secret = vec![0u8; len];
    for byte_idx in 0..len {
        let mut val = 0u8;
        for i in 0..threshold {
            val ^= gf_mul(used[i].data[byte_idx], lagrange[i]);
        }
        secret[byte_idx] = val;
    }

    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_combine_3_of_5_any_subset() {
        let secret = *b"ISOTOPE-V6-MASTER-SEED-32-BYTES!";
        let shards = split_secret(&secret, 3, 5).unwrap();
        assert_eq!(shards.len(), 5);

        // Verify string roundtrip & checksum verification
        let encoded: Vec<String> = shards.iter().map(RecoveryShard::encode).collect();
        let decoded: Vec<RecoveryShard> = encoded
            .iter()
            .map(|s| RecoveryShard::decode(s).unwrap())
            .collect();

        // Any 3 of 5 reconstruct identically
        for combo in [
            [0, 1, 2],
            [0, 2, 4],
            [1, 3, 4],
            [2, 3, 4],
            [0, 1, 4],
        ] {
            let subset = vec![
                decoded[combo[0]].clone(),
                decoded[combo[1]].clone(),
                decoded[combo[2]].clone(),
            ];
            let recovered = combine_shards(&subset).unwrap();
            assert_eq!(recovered, secret);
        }

        // Fewer than M must fail
        assert!(combine_shards(&decoded[..2]).is_err());

        // Single-bit corruption in encoded string must be rejected by BLAKE3 checksum
        let mut tampered = encoded[0].clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == '0' { '1' } else { '0' });
        assert!(RecoveryShard::decode(&tampered).is_err());
    }
}
