//! # isotope-vault
//!
//! Block-encrypted virtual filesystem and fixed-size dual-region plausible deniability
//! `HiddenVault` for ISOTOPE v0.1.0.

pub mod block;
pub mod bookmarks;
pub mod error;
pub mod filesystem;
pub mod hidden;
pub mod transcript;

pub use bookmarks::{
    format_invite_uri, is_protected_vault_entry, load_bookmarks, load_profile, load_trust_store,
    parse_invite_uri, save_bookmarks, save_profile, save_trust_store, upsert_bookmark, HubBookmark,
    ParsedInviteUri, TransportKind, VaultProfile,
};
pub use error::VaultError;
pub use filesystem::{Directory, FileEntry, Vault};
pub use hidden::{HiddenVault, DEFAULT_HIDDEN_VAULT_BLOCKS};
pub use transcript::{TranscriptEntry, TranscriptStore};
