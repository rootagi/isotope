use anyhow::{Result, Context, bail};
use blake3::Hasher;
use chacha20poly1305::{ChaCha20Poly1305, aead::{Aead, KeyInit}};

use super::keys::ZeroizableKeypair;

pub trait HsmProvider: Send + Sync {
    fn get_public_key(&self) -> Result<Vec<u8>>;
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>>;
    fn decrypt(&self, ciphertext: &[u8]) -> Result<Vec<u8>>;
    fn is_available(&self) -> bool;
}

pub struct SoftwareHsm {
    keypair: Option<ZeroizableKeypair>,
}

impl SoftwareHsm {
    pub fn new() -> Self {
        Self { keypair: None }
    }

    pub fn load_keypair(&mut self, keypair: ZeroizableKeypair) {
        self.keypair = Some(keypair);
    }
}

impl Default for SoftwareHsm {
    fn default() -> Self {
        Self::new()
    }
}

