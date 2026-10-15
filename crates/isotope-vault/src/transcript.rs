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

