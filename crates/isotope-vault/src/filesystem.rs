use std::fs::{File, OpenOptions};
use std::io::{Read, Write, Seek, SeekFrom};
use std::path::Path;
use std::collections::HashMap;
use chacha20poly1305::Key;
use anyhow::{Result, bail, Context};
use serde::{Serialize, Deserialize};
use rand::{RngCore, rngs::OsRng};
use zeroize::Zeroize;

use isotope_crypto::keys::{derive_key as kdf_derive_key, validate_password};
use super::block::{BLOCK_SIZE, PAYLOAD_SIZE, HEADER_SALT_SIZE, prepare_block, open_block};

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Directory {
    pub files: HashMap<String, FileEntry>,
    #[serde(default)]
    pub free_blocks: Vec<u64>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct FileEntry {
    pub size: u64,
    pub blocks: Vec<u64>,
}

pub struct Vault {
    pub file: File,
    pub key: Key,
    pub directory: Directory,
    /// Next relative block index (relative to `region_start_block`) available to allocate.
    pub total_blocks: u64,
    /// Absolute starting block index of this volume inside the container file (`0` for standard/outer, `mid` for hidden inner).
    pub(crate) region_start_block: u64,
    /// Optional fixed capacity (in blocks) for fixed-size hidden-volume partitions.
    pub(crate) region_max_blocks: Option<u64>,
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.key.as_mut_slice().zeroize();
    }
}

