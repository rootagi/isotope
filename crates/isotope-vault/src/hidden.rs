//! TrueCrypt-style fixed-size dual-region plausible-deniability vault.
//!
//! Layout of a container with `N = total_size_blocks` (N >= 8):
//! - Bytes `0..32`                 : Container CSPRNG salt
//! - Blocks `[0 .. N/2)`           : Outer (decoy) volume, metadata at block `0`, key = Argon2id(outer_pass, salt)
//! - Blocks `[N/2 .. N)`           : Hidden (real) volume, metadata at block `N/2`, key = Argon2id(inner_pass, salt ^ MAGIC)
//!
//! Unused blocks are initialized with CSPRNG noise, and neither partition can grow past its
//! half-boundary, keeping container file size strictly constant and preserving deniability.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use anyhow::{Result, bail};
use rand::{RngCore, rngs::OsRng};

use isotope_crypto::keys::validate_password;
use super::block::{BLOCK_SIZE, HEADER_SALT_SIZE};
use super::filesystem::Vault;

const HIDDEN_VOLUME_MAGIC: [u8; 32] = [
    0x7a, 0x3f, 0x8c, 0x2d, 0xe1, 0x9b, 0x5f, 0x0a,
    0xc4, 0x72, 0x1e, 0x88, 0x3d, 0xa6, 0x59, 0xf0,
    0x2b, 0x94, 0x6d, 0xe3, 0x17, 0x8a, 0x4c, 0xf5,
    0x0d, 0x61, 0xb8, 0x23, 0x9e, 0x47, 0xca, 0x76,
];

/// Default container size when auto-creating a dual-volume vault (256 blocks = ~1 MiB).
pub const DEFAULT_HIDDEN_VAULT_BLOCKS: u64 = 256;

pub struct HiddenVault {
    inner_vault: Vault,
    is_inner_volume: bool,
}

