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

