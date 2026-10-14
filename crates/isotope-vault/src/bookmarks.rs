//! Encrypted Hub Bookmarks, Profile Metadata, and TOFU Pins stored inside an unlocked Vault.
//!
//! Because bookmarks live inside the active `Vault` compartment, Real and Duress unlocks
//! automatically have completely separate, deniable bookmark & peer-trust lists!

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::Vault;
use isotope_crypto::TrustStore;

pub const BOOKMARKS_VAULT_ENTRY: &str = ".isotope_bookmarks.json";
pub const PROFILE_VAULT_ENTRY: &str = ".isotope_profile.json";
pub const TRUST_VAULT_ENTRY: &str = ".isotope_trust.json";

/// Returns `true` if `name` is an internal ISOTOPE system metadata file inside a Vault
/// (e.g. `.isotope_bookmarks.json`, `.isotope_profile.json`, `.isotope_trust.json`,
/// `.isotope_transcripts.json`) that should be hidden by default and protected from shredding.
pub fn is_protected_vault_entry(name: &str) -> bool {
    name.starts_with(".isotope_") && name.ends_with(".json")
}

/// Transport route selected for connecting to a Hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportKind {
    /// Default Tor SOCKS5 proxy (`127.0.0.1:9050`).
    TorSocks5(String),
    /// Comma-separated multi-hop SOCKS5 proxy chain.
    MultiHopChain(String),
    /// Direct TCP connection (loopback or LAN — shows explicit OPSEC warning for non-loopback).
    Direct,
}

impl Default for TransportKind {
    fn default() -> Self {
        Self::TorSocks5("127.0.0.1:9050".into())
    }
}

impl TransportKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::TorSocks5(_) => "Tor SOCKS5",
            Self::MultiHopChain(_) => "Multi-Hop Chain",
            Self::Direct => "Direct LAN/Local",
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::TorSocks5(_) => "TOR",
            Self::MultiHopChain(_) => "CHAIN",
            Self::Direct => "DIRECT",
        }
    }
}

/// Saved Hub connection entry encrypted inside the Vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubBookmark {
    pub label: String,
    pub address: String,
    pub pinned_fingerprint: String,
    pub default_channel: String,
    pub transport: TransportKind,
    pub cover_traffic: bool,
    pub last_connected_unix: Option<i64>,
}

/// User profile preferences stored inside the unlocked Vault compartment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultProfile {
    pub callsign: String,
    pub transcript_logging_enabled: bool,
    pub preferred_theme: String,
}

impl Default for VaultProfile {
    fn default() -> Self {
        Self {
            callsign: "operative".into(),
            transcript_logging_enabled: false, // OPSEC default: RAM-only unless opted in!
            preferred_theme: "auto".into(),
        }
    }
}

/// Load encrypted Hub bookmarks from the active Vault compartment (empty list if none yet).
pub fn load_bookmarks(vault: &mut Vault) -> Vec<HubBookmark> {
    match vault.read_file(BOOKMARKS_VAULT_ENTRY) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Persist encrypted Hub bookmarks into the active Vault compartment.
pub fn save_bookmarks(vault: &mut Vault, bookmarks: &[HubBookmark]) -> Result<()> {
    let bytes = serde_json::to_vec(bookmarks)?;
    vault.write_file(BOOKMARKS_VAULT_ENTRY, &bytes)
}

/// Upsert a Hub bookmark by `(address)` and save to the Vault.
pub fn upsert_bookmark(vault: &mut Vault, entry: HubBookmark) -> Result<Vec<HubBookmark>> {
    let mut list = load_bookmarks(vault);
    if let Some(existing) = list.iter_mut().find(|b| b.address == entry.address) {
        *existing = entry;
    } else {
        list.push(entry);
    }
    save_bookmarks(vault, &list)?;
    Ok(list)
}

/// Load encrypted profile settings from the Vault.
pub fn load_profile(vault: &mut Vault) -> VaultProfile {
    match vault.read_file(PROFILE_VAULT_ENTRY) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => VaultProfile::default(),
    }
}

/// Save encrypted profile settings into the Vault.
pub fn save_profile(vault: &mut Vault, profile: &VaultProfile) -> Result<()> {
    let bytes = serde_json::to_vec(profile)?;
    vault.write_file(PROFILE_VAULT_ENTRY, &bytes)
}

/// Load TOFU peer & Hub trust records from the Vault.
pub fn load_trust_store(vault: &mut Vault) -> TrustStore {
    match vault.read_file(TRUST_VAULT_ENTRY) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => TrustStore::default(),
    }
}

/// Persist TOFU peer & Hub trust records into the Vault.
pub fn save_trust_store(vault: &mut Vault, store: &TrustStore) -> Result<()> {
    let bytes = serde_json::to_vec(store)?;
    vault.write_file(TRUST_VAULT_ENTRY, &bytes)
}

/// Parsed `isotope://<address>?fp=<fingerprint>&ch=<channel>` invite token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInviteUri {
    pub address: String,
    pub fingerprint: Option<String>,
    pub channel: Option<String>,
}

/// Format a shareable one-line `isotope://` Hub invite URI.
pub fn format_invite_uri(address: &str, fingerprint: &str, channel: &str) -> String {
    let clean_ch = channel.trim_start_matches('#');
    format!("isotope://{address}?fp={fingerprint}&ch={clean_ch}")
}

/// Parse an `isotope://addr:port?fp=...&ch=...` invite URI pasted into the TUI connection form.
pub fn parse_invite_uri(input: &str) -> Result<ParsedInviteUri> {
    let trimmed = input.trim();
    let rest = trimmed
        .strip_prefix("isotope://")
        .ok_or_else(|| anyhow::anyhow!("Not an isotope:// URI"))?;
    let (addr, query) = match rest.split_once('?') {
        Some((a, q)) => (a.trim(), Some(q)),
        None => (rest.trim(), None),
    };
    if addr.is_empty() || !addr.contains(':') {
        bail!("Invite URI missing host:port");
    }
    let mut fp = None;
    let mut ch = None;
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "fp" if !v.is_empty() => fp = Some(v.to_string()),
                    "ch" if !v.is_empty() => ch = Some(v.trim_start_matches('#').to_string()),
                    _ => {}
                }
            }
        }
    }
    Ok(ParsedInviteUri {
        address: addr.to_string(),
        fingerprint: fp,
        channel: ch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_uri_roundtrips() {
        let uri = format_invite_uri("abc12345.onion:7878", "ISO_FP_999", "#ops");
        let parsed = parse_invite_uri(&uri).unwrap();
        assert_eq!(parsed.address, "abc12345.onion:7878");
        assert_eq!(parsed.fingerprint.as_deref(), Some("ISO_FP_999"));
        assert_eq!(parsed.channel.as_deref(), Some("ops"));
    }
}
