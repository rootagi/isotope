//! Deterministic Safety Numbers, Visual Emoji/Glyph Fingerprints, and TOFU Peer Verification.
//!
//! Computes symmetric 60-digit Safety Numbers (`12 × 5`-digit blocks, Signal-style) and
//! 6-symbol visual verification glyphs from `BLAKE3("ISOTOPE-V6-SAFETY" || sort(pk_a, pk_b))`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

const VISUAL_GLYPHS: &[&str] = &[
    "◆", "◈", "⬡", "⬢", "▲", "▼", "◀", "▶", "★", "✦", "❖", "◎", "⊕", "⊗", "⊞", "⊠",
    "⌘", "⌬", "⏣", "⚡", "☢", "☣", "☤", "⚷", "⛨", "⚚", "⚛", "⚜", "⟐", "⟑", "⬟", "⬠",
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

