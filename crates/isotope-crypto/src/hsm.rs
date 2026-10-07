use anyhow::{Result, Context, bail};
use blake3::Hasher;
use chacha20poly1305::{ChaCha20Poly1305, aead::{Aead, KeyInit}};

use super::keys::ZeroizableKeypair;

