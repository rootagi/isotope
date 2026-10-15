//! Opt-in encrypted Vault-backed chat transcript log with in-memory full-text search.
//!
//! OPSEC guarantee: disabled by default, automatically disabled in Ghost/Ephemeral mode
//! and under Duress unlock, and cryptographically wiped on `/nuke` or panic shred.

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::Vault;

pub const TRANSCRIPT_VAULT_ENTRY: &str = ".isotope_transcripts.json";
const MAX_STORED_ENTRIES: usize = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptEntry {
    pub id: String,
    pub channel: String,
    pub sender: String,
    pub body: String,
    pub timestamp: DateTime<Utc>,
    pub e2ee_verified: bool,
    pub is_anon_ring: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct TranscriptStore {
    pub enabled: bool,
    pub entries: Vec<TranscriptEntry>,
}

