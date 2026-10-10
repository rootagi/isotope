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

