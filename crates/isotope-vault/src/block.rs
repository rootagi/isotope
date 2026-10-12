use anyhow::{Result, anyhow, bail};
use chacha20poly1305::{
    XChaCha20Poly1305, Key, XNonce, AeadCore,
    aead::{Aead, KeyInit}
};
use rand::rngs::OsRng;

pub const BLOCK_SIZE: usize = 4096;
