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

impl Vault {
    pub fn open<P: AsRef<Path>>(path: P, password: &str) -> Result<Self> {
        let path = path.as_ref();
        let exists = path.exists();

        if !exists {
            validate_password(password)?;
        }

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;

        if !exists {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = file.metadata() {
                    let mut perms = meta.permissions();
                    perms.set_mode(0o600);
                    let _ = file.set_permissions(perms);
                }
            }

            let mut salt = [0u8; HEADER_SALT_SIZE];
            OsRng.fill_bytes(&mut salt);
            file.write_all(&salt)?;

            let key = Self::derive_key(password, &salt)?;

            let mut vault = Self {
                file,
                key,
                directory: Directory::default(),
                total_blocks: 1, // Block 0 is metadata
                region_start_block: 0,
                region_max_blocks: None,
            };

            vault.write_metadata()?;
            vault.file.sync_all()?;
            return Ok(vault);
        }

        let mut salt = [0u8; HEADER_SALT_SIZE];
        if file.read_exact(&mut salt).is_err() {
            bail!("Vault file too short");
        }

        let key = Self::derive_key(password, &salt)?;
        let metadata = file.metadata()?;
        let len = metadata.len();
        if len < HEADER_SALT_SIZE as u64 {
            bail!("Corrupted vault");
        }
        let total_blocks = (len - HEADER_SALT_SIZE as u64) / BLOCK_SIZE as u64;

        Self::open_region(file, key, 0, None, total_blocks)
    }

    /// Opens an existing volume region inside an open container file.
    pub(crate) fn open_region(
        file: File,
        key: Key,
        region_start_block: u64,
        region_max_blocks: Option<u64>,
        fallback_total_blocks: u64,
    ) -> Result<Self> {
        let mut vault = Self {
            file,
            key,
            directory: Directory::default(),
            total_blocks: fallback_total_blocks.max(1),
            region_start_block,
            region_max_blocks,
        };

        vault.read_metadata()?;

        // Compute the highest allocated block inside this region so fixed-size partitions
        // know where to allocate next without colliding with used blocks or growing EOF.
        let mut max_used = 0u64; // block 0 is metadata
        for entry in vault.directory.files.values() {
            for &b in &entry.blocks {
                if b > max_used {
                    max_used = b;
                }
            }
        }
        for &b in &vault.directory.free_blocks {
            if b > max_used {
                max_used = b;
            }
        }
        if region_max_blocks.is_some() {
            vault.total_blocks = max_used + 1;
        } else {
            vault.total_blocks = fallback_total_blocks.max(max_used + 1);
        }

        Ok(vault)
    }

    /// Initializes a brand-new encrypted metadata block at `region_start_block` inside a pre-allocated container.
    pub(crate) fn init_region(
        file: File,
        key: Key,
        region_start_block: u64,
        region_max_blocks: u64,
    ) -> Result<Self> {
        let mut vault = Self {
            file,
            key,
            directory: Directory::default(),
            total_blocks: 1,
            region_start_block,
            region_max_blocks: Some(region_max_blocks),
        };
        vault.write_metadata()?;
        vault.file.sync_all()?;
        Ok(vault)
    }

    pub fn derive_key(password: &str, salt: &[u8]) -> Result<Key> {
        kdf_derive_key(password, salt)
    }

    fn block_offset(&self, rel_block_idx: u64) -> Result<u64> {
        if let Some(max) = self.region_max_blocks {
            if rel_block_idx >= max {
                bail!(
                    "Vault partition capacity exceeded ({} >= {} blocks)",
                    rel_block_idx,
                    max
                );
            }
        }
        let abs_idx = self.region_start_block + rel_block_idx;
        Ok(HEADER_SALT_SIZE as u64 + abs_idx * BLOCK_SIZE as u64)
    }

    fn read_metadata(&mut self) -> Result<()> {
        let offset = self.block_offset(0)?;
        self.file.seek(SeekFrom::Start(offset))?;
        let mut block = vec![0u8; BLOCK_SIZE];
        if self.file.read_exact(&mut block).is_err() {
            bail!("Could not read metadata block");
        }

        let plaintext = open_block(&self.key, &block)?;

        let len_bytes: [u8; 4] = plaintext[..4].try_into()?;
        let len = u32::from_be_bytes(len_bytes) as usize;

        if len > plaintext.len() - 4 {
            bail!("Corrupt metadata length");
        }

        let dir_data = &plaintext[4..4 + len];
        self.directory = bincode::deserialize(dir_data)?;

        Ok(())
    }

    fn write_metadata(&mut self) -> Result<()> {
        let data = bincode::serialize(&self.directory)?;
        if data.len() > PAYLOAD_SIZE - 4 {
            bail!("Directory too large for metadata block");
        }

        let mut plaintext = Vec::with_capacity(4 + data.len());
        plaintext.extend_from_slice(&(data.len() as u32).to_be_bytes());
        plaintext.extend_from_slice(&data);

        let block = prepare_block(&self.key, &plaintext)?;

        let offset = self.block_offset(0)?;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(&block)?;
        self.file.sync_data()?;
        Ok(())
    }

    fn allocate_block(&mut self) -> Result<u64> {
        if let Some(recycled) = self.directory.free_blocks.pop() {
            return Ok(recycled);
        }
        let index = self.total_blocks;
        if let Some(max) = self.region_max_blocks {
            if index >= max {
                bail!("Vault partition full (max {} blocks)", max);
            }
        }
        self.total_blocks += 1;
        Ok(index)
    }

    pub fn write_file(&mut self, filename: &str, data: &[u8]) -> Result<()> {
        let safe_name = Path::new(filename)
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid vault filename")?
            .to_string();

        // Check capacity before writing if overwriting or adding in fixed-size partition
        let needed_blocks = if data.is_empty() {
            1u64
        } else {
            data.len().div_ceil(PAYLOAD_SIZE) as u64
        };
        let old_blocks = self
            .directory
            .files
            .get(&safe_name)
            .map(|e| e.blocks.len() as u64)
            .unwrap_or(0);
        if let Some(max) = self.region_max_blocks {
            let available = max
                .saturating_sub(self.total_blocks)
                .saturating_add(self.directory.free_blocks.len() as u64)
                .saturating_add(old_blocks);
            if needed_blocks > available {
                bail!(
                    "Not enough space in vault partition (need {} blocks, {} free)",
                    needed_blocks,
                    available
                );
            }
        }

        // Reclaim old blocks if overwriting an existing file
        if let Some(prev) = self.directory.files.remove(&safe_name) {
            self.directory.free_blocks.extend(prev.blocks);
        }

        let mut blocks = Vec::new();
        if data.is_empty() {
            let block_data = prepare_block(&self.key, &[])?;
            let block_idx = self.allocate_block()?;
            let offset = self.block_offset(block_idx)?;
            self.file.seek(SeekFrom::Start(offset))?;
            self.file.write_all(&block_data)?;
            blocks.push(block_idx);
        } else {
            for chunk in data.chunks(PAYLOAD_SIZE) {
                let block_data = prepare_block(&self.key, chunk)?;
                let block_idx = self.allocate_block()?;
                let offset = self.block_offset(block_idx)?;
                self.file.seek(SeekFrom::Start(offset))?;
                self.file.write_all(&block_data)?;
                blocks.push(block_idx);
            }
        }

        self.directory.files.insert(
            safe_name,
            FileEntry {
                size: data.len() as u64,
                blocks,
            },
        );

        self.write_metadata()?;
        Ok(())
    }

    pub fn read_file(&mut self, filename: &str) -> Result<Vec<u8>> {
        let entry = self
            .directory
            .files
            .get(filename)
            .context("File not found")?
            .clone();

        let mut file_data = Vec::with_capacity(entry.size as usize);

        for &block_idx in &entry.blocks {
            let offset = self.block_offset(block_idx)?;
            self.file.seek(SeekFrom::Start(offset))?;
            let mut buf = vec![0u8; BLOCK_SIZE];
            self.file.read_exact(&mut buf)?;

            let plaintext = open_block(&self.key, &buf)?;
            file_data.extend_from_slice(&plaintext);
        }

        file_data.truncate(entry.size as usize);
        Ok(file_data)
    }

    pub fn delete_file(&mut self, filename: &str) -> Result<()> {
        let entry = self
            .directory
            .files
            .remove(filename)
            .context("File not found in vault")?;

        // Overwrite freed data blocks with fresh CSPRNG bytes for anti-forensics
        let mut noise = vec![0u8; BLOCK_SIZE];
        for &block_idx in &entry.blocks {
            OsRng.fill_bytes(&mut noise);
            let offset = self.block_offset(block_idx)?;
            self.file.seek(SeekFrom::Start(offset))?;
            self.file.write_all(&noise)?;
            self.directory.free_blocks.push(block_idx);
        }

        self.write_metadata()?;
        Ok(())
    }

    pub fn list_files(&self) -> Vec<String> {
        let mut names: Vec<String> = self.directory.files.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn list_files_with_sizes(&self) -> Vec<(String, u64)> {
        let mut items: Vec<(String, u64)> = self
            .directory
            .files
            .iter()
            .map(|(name, entry)| (name.clone(), entry.size))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        items
    }
}
