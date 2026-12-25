//! TrueCrypt-style fixed-size dual-region plausible-deniability vault.
//!
//! Layout of a container with `N = total_size_blocks` (N >= 8):
//! - Bytes `0..32`                 : Container CSPRNG salt
//! - Blocks `[0 .. N/2)`           : Outer (decoy) volume, metadata at block `0`, key = Argon2id(outer_pass, salt)
//! - Blocks `[N/2 .. N)`           : Hidden (real) volume, metadata at block `N/2`, key = Argon2id(inner_pass, salt ^ MAGIC)
//!
//! Unused blocks are initialized with CSPRNG noise, and neither partition can grow past its
//! half-boundary, keeping container file size strictly constant and preserving deniability.

use anyhow::{bail, Result};
use rand::{rngs::OsRng, RngCore};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use super::block::{BLOCK_SIZE, HEADER_SALT_SIZE};
use super::filesystem::Vault;
use isotope_crypto::keys::validate_password;

const HIDDEN_VOLUME_MAGIC: [u8; 32] = [
    0x7a, 0x3f, 0x8c, 0x2d, 0xe1, 0x9b, 0x5f, 0x0a, 0xc4, 0x72, 0x1e, 0x88, 0x3d, 0xa6, 0x59, 0xf0,
    0x2b, 0x94, 0x6d, 0xe3, 0x17, 0x8a, 0x4c, 0xf5, 0x0d, 0x61, 0xb8, 0x23, 0x9e, 0x47, 0xca, 0x76,
];

/// Default container size when auto-creating a dual-volume vault (256 blocks = ~1 MiB).
pub const DEFAULT_HIDDEN_VAULT_BLOCKS: u64 = 256;

pub struct HiddenVault {
    inner_vault: Vault,
    is_inner_volume: bool,
}

impl HiddenVault {
    pub fn vault_mut(&mut self) -> &mut Vault {
        &mut self.inner_vault
    }

    /// Creates a fixed-size dual-region vault container with distinct outer (decoy) and
    /// inner (hidden/real) volumes. Returns an open handle to the inner volume.
    pub fn create<P: AsRef<Path>>(
        path: P,
        outer_password: &str,
        inner_password: &str,
        total_size_blocks: u64,
    ) -> Result<Self> {
        let path = path.as_ref();

        if path.exists() {
            bail!("Hidden vault file already exists");
        }
        if outer_password == inner_password {
            bail!("Outer and inner vault passwords must be distinct");
        }
        validate_password(outer_password)?;
        validate_password(inner_password)?;

        if total_size_blocks < 8 {
            bail!("Hidden vault needs at least 8 blocks (4 per volume)");
        }

        let half_blocks = total_size_blocks / 2;
        let outer_cap = half_blocks;
        let inner_cap = total_size_blocks - half_blocks;

        let mut salt = [0u8; HEADER_SALT_SIZE];
        OsRng.fill_bytes(&mut salt);

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = file.metadata() {
                let mut perms = meta.permissions();
                perms.set_mode(0o600);
                let _ = file.set_permissions(perms);
            }
        }

        file.write_all(&salt)?;

        // Fill every block with indistinguishable CSPRNG noise
        let mut random_block = vec![0u8; BLOCK_SIZE];
        for _ in 0..total_size_blocks {
            OsRng.fill_bytes(&mut random_block);
            file.write_all(&random_block)?;
        }
        file.sync_all()?;

        // Initialize outer volume metadata at block 0
        let outer_key = Vault::derive_key(outer_password, &salt)?;
        let outer_file = file.try_clone()?;
        let _outer = Vault::init_region(outer_file, outer_key, 0, outer_cap)?;

        // Initialize inner (hidden) volume metadata at block `half_blocks`
        let inner_salt = Self::xor_salt(&salt);
        let inner_key = Vault::derive_key(inner_password, &inner_salt)?;
        let inner_vault = Vault::init_region(file, inner_key, half_blocks, inner_cap)?;

        Ok(Self {
            inner_vault,
            is_inner_volume: true,
        })
    }

    /// Opens an existing vault container (either a dual-region `HiddenVault` or a standard `Vault`).
    /// Tries the outer slot first, then the hidden inner slot.
    pub fn open<P: AsRef<Path>>(path: P, password: &str) -> Result<Self> {
        let path = path.as_ref();
        let mut probe = File::open(path)?;
        let metadata = probe.metadata()?;
        if metadata.len() < (HEADER_SALT_SIZE + BLOCK_SIZE) as u64 {
            bail!("Vault file too short");
        }

        let mut salt = [0u8; HEADER_SALT_SIZE];
        probe.read_exact(&mut salt)?;
        let total_blocks = (metadata.len() - HEADER_SALT_SIZE as u64) / BLOCK_SIZE as u64;
        drop(probe);

        let half_blocks = total_blocks / 2;

        // 1. Try Outer Volume (block 0, bounded to first half if large enough to be dual-region)
        let outer_key = Vault::derive_key(password, &salt)?;
        let outer_file = OpenOptions::new().read(true).write(true).open(path)?;
        let outer_cap = if total_blocks >= 8 {
            Some(half_blocks)
        } else {
            None
        };
        if let Ok(vault) = Vault::open_region(outer_file, outer_key, 0, outer_cap, total_blocks) {
            return Ok(Self {
                inner_vault: vault,
                is_inner_volume: false,
            });
        }

        // 2. Try Hidden Inner Volume (block `half_blocks`, bounded to second half)
        if total_blocks >= 8 {
            let inner_salt = Self::xor_salt(&salt);
            let inner_key = Vault::derive_key(password, &inner_salt)?;
            let inner_file = OpenOptions::new().read(true).write(true).open(path)?;
            let inner_cap = total_blocks - half_blocks;
            if let Ok(vault) = Vault::open_region(
                inner_file,
                inner_key,
                half_blocks,
                Some(inner_cap),
                inner_cap,
            ) {
                return Ok(Self {
                    inner_vault: vault,
                    is_inner_volume: true,
                });
            }
        }

        bail!("Invalid password or corrupted vault")
    }

    fn xor_salt(salt: &[u8; 32]) -> [u8; 32] {
        let mut result = [0u8; 32];
        for i in 0..32 {
            result[i] = salt[i] ^ HIDDEN_VOLUME_MAGIC[i];
        }
        result
    }

    pub fn is_inner(&self) -> bool {
        self.is_inner_volume
    }

    pub fn read_file(&mut self, filename: &str) -> Result<Vec<u8>> {
        self.inner_vault.read_file(filename)
    }

    pub fn write_file(&mut self, filename: &str, data: &[u8]) -> Result<()> {
        self.inner_vault.write_file(filename, data)
    }

    pub fn delete_file(&mut self, filename: &str) -> Result<()> {
        self.inner_vault.delete_file(filename)
    }

    pub fn list_files(&self) -> Vec<String> {
        self.inner_vault.list_files()
    }

    pub fn list_files_with_sizes(&self) -> Vec<(String, u64)> {
        self.inner_vault.list_files_with_sizes()
    }
}
