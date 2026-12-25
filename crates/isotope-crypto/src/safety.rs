//! Deterministic Safety Numbers, Visual Emoji/Glyph Fingerprints, and TOFU Peer Verification.
//!
//! Computes symmetric 60-digit Safety Numbers (`12 × 5`-digit blocks, Signal-style) and
//! 6-symbol visual verification glyphs from `BLAKE3("ISOTOPE-V6-SAFETY" || sort(pk_a, pk_b))`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

const VISUAL_GLYPHS: &[&str] = &[
    "◆", "◈", "⬡", "⬢", "▲", "▼", "◀", "▶", "★", "✦", "❖", "◎", "⊕", "⊗", "⊞", "⊠", "⌘", "⌬", "⏣",
    "⚡", "☢", "☣", "☤", "⚷", "⛨", "⚚", "⚛", "⚜", "⟐", "⟑", "⬟", "⬠",
];

/// Deterministic symmetric verification fingerprint shared by both parties.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyNumber {
    /// 60 digits formatted as 12 groups of 5 digits (`XXXXX XXXXX ...`).
    pub numeric: String,
    /// 6 deterministic tactical glyphs for quick out-of-band visual comparison.
    pub visual_glyphs: String,
    /// Raw 32-byte digest suitable for QR encoding.
    pub raw_digest: [u8; 32],
}

impl SafetyNumber {
    /// Derive a symmetric Safety Number independent of party ordering.
    pub fn compute(local_pk: &[u8], peer_pk: &[u8]) -> Self {
        let (first, second) = if local_pk <= peer_pk {
            (local_pk, peer_pk)
        } else {
            (peer_pk, local_pk)
        };

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ISOTOPE-V6-SAFETY-NUMBER");
        hasher.update(&(first.len() as u32).to_be_bytes());
        hasher.update(first);
        hasher.update(&(second.len() as u32).to_be_bytes());
        hasher.update(second);

        let mut xof = hasher.finalize_xof();
        let mut raw_digest = [0u8; 32];
        xof.fill(&mut raw_digest);

        let mut expanded = [0u8; 48];
        xof.fill(&mut expanded);

        // 12 groups of 5 digits (each from 4 bytes mod 100_000)
        let mut groups = Vec::with_capacity(12);
        for chunk in expanded.chunks_exact(4) {
            let v = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) % 100_000;
            groups.push(format!("{v:05}"));
        }
        let numeric = groups.join(" ");

        let visual_glyphs = raw_digest[..6]
            .iter()
            .map(|&b| VISUAL_GLYPHS[(b as usize) % VISUAL_GLYPHS.len()])
            .collect::<Vec<_>>()
            .join(" ");

        Self {
            numeric,
            visual_glyphs,
            raw_digest,
        }
    }

    /// Short 12-char summary for compact status pills.
    pub fn short_id(&self) -> String {
        hex::encode(&self.raw_digest[..6]).to_uppercase()
    }

    /// Payload string suitable for rendering as a terminal QR code.
    pub fn qr_payload(&self, peer_name: &str) -> String {
        format!(
            "isotope-verify://{}?sn={}",
            peer_name,
            hex::encode(self.raw_digest)
        )
    }
}

/// Trust-On-First-Use (TOFU) verification state for a peer or Hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustState {
    /// First seen and auto-pinned (not yet manually verified out-of-band).
    TofuPinned,
    /// Explicitly verified out-of-band by operator via `/verify`.
    Verified,
    /// CRITICAL: Observed public key differs from pinned key (potential MITM!).
    KeyChanged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerTrustRecord {
    pub handle: String,
    pub pinned_fingerprint: String,
    pub state: TrustState,
    pub first_seen_unix: i64,
    pub last_verified_unix: Option<i64>,
}

/// Persistent TOFU peer & Hub verification registry (stored inside encrypted Vault).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrustStore {
    pub records: HashMap<String, PeerTrustRecord>,
}

impl TrustStore {
    /// Observe a peer or Hub's identity fingerprint. Returns the resulting `TrustState`.
    pub fn observe(&mut self, handle: &str, fingerprint: &str, now_unix: i64) -> TrustState {
        if let Some(rec) = self.records.get_mut(handle) {
            if rec.pinned_fingerprint == fingerprint {
                rec.state
            } else {
                rec.state = TrustState::KeyChanged;
                TrustState::KeyChanged
            }
        } else {
            self.records.insert(
                handle.to_string(),
                PeerTrustRecord {
                    handle: handle.to_string(),
                    pinned_fingerprint: fingerprint.to_string(),
                    state: TrustState::TofuPinned,
                    first_seen_unix: now_unix,
                    last_verified_unix: None,
                },
            );
            TrustState::TofuPinned
        }
    }

    /// Explicitly mark a peer/Hub fingerprint as out-of-band verified (or re-pin after key rotation).
    pub fn mark_verified(&mut self, handle: &str, fingerprint: &str, now_unix: i64) {
        self.records.insert(
            handle.to_string(),
            PeerTrustRecord {
                handle: handle.to_string(),
                pinned_fingerprint: fingerprint.to_string(),
                state: TrustState::Verified,
                first_seen_unix: now_unix,
                last_verified_unix: Some(now_unix),
            },
        );
    }

    pub fn state_of(&self, handle: &str) -> Option<TrustState> {
        self.records.get(handle).map(|r| r.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safety_number_is_symmetric_and_60_digits() {
        let a = [0x11u8; 32];
        let b = [0x22u8; 32];
        let sn_ab = SafetyNumber::compute(&a, &b);
        let sn_ba = SafetyNumber::compute(&b, &a);
        assert_eq!(sn_ab, sn_ba);
        let digits: String = sn_ab
            .numeric
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        assert_eq!(digits.len(), 60);
        assert_eq!(sn_ab.visual_glyphs.split_whitespace().count(), 6);
    }

    #[test]
    fn tofu_detects_key_change_mitm() {
        let mut store = TrustStore::default();
        assert_eq!(store.observe("alice", "FP_A", 100), TrustState::TofuPinned);
        store.mark_verified("alice", "FP_A", 105);
        assert_eq!(store.observe("alice", "FP_A", 110), TrustState::Verified);
        // MITM substitutes different key
        assert_eq!(
            store.observe("alice", "FP_EVIL", 120),
            TrustState::KeyChanged
        );
    }
}
