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

