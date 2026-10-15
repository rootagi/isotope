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

impl TranscriptStore {
    pub fn load_from_vault(vault: &mut Vault, enabled: bool) -> Self {
        if !enabled {
            return Self {
                enabled: false,
                entries: Vec::new(),
            };
        }
        let entries = match vault.read_file(TRANSCRIPT_VAULT_ENTRY) {
            Ok(bytes) => serde_json::from_slice::<Vec<TranscriptEntry>>(&bytes).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Self { enabled, entries }
    }

    pub fn append(&mut self, entry: TranscriptEntry, vault: Option<&mut Vault>) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_STORED_ENTRIES {
            let drain = self.entries.len() - MAX_STORED_ENTRIES;
            self.entries.drain(..drain);
        }
        if let Some(v) = vault {
            let bytes = serde_json::to_vec(&self.entries)?;
            v.write_file(TRANSCRIPT_VAULT_ENTRY, &bytes)?;
        }
        Ok(())
    }

    /// Case-insensitive search across decrypted transcript entries (newest first).
    pub fn search(&self, query: &str, limit: usize) -> Vec<&TranscriptEntry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.entries.iter().rev().take(limit).collect();
        }
        self.entries
            .iter()
            .rev()
            .filter(|e| {
                e.body.to_lowercase().contains(&q)
                    || e.sender.to_lowercase().contains(&q)
                    || e.channel.to_lowercase().contains(&q)
            })
            .take(limit)
            .collect()
    }

    /// Zeroize in-memory transcript entries and delete encrypted file from Vault.
    pub fn wipe(&mut self, vault: Option<&mut Vault>) {
        for e in &mut self.entries {
            e.body.zeroize();
            e.sender.zeroize();
        }
        self.entries.clear();
        if let Some(v) = vault {
            let _ = v.delete_file(TRANSCRIPT_VAULT_ENTRY);
        }
    }
}
