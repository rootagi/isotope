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

