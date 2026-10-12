use anyhow::{Result, anyhow, bail};
use chacha20poly1305::{
    XChaCha20Poly1305, Key, XNonce, AeadCore,
    aead::{Aead, KeyInit}
};
use rand::rngs::OsRng;

pub const BLOCK_SIZE: usize = 4096;
pub const NONCE_SIZE: usize = 24;
pub const TAG_SIZE: usize = 16;
pub const PAYLOAD_SIZE: usize = BLOCK_SIZE - NONCE_SIZE - TAG_SIZE; // 4056
pub const HEADER_SALT_SIZE: usize = 32;

