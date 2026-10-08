use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use anyhow::{Result, Context, bail};
use serde::{Serialize, Deserialize};
use snow::Builder;
use chacha20poly1305::{ChaCha20Poly1305, aead::{Aead, KeyInit}};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use base64::prelude::*;
use blake3::Hasher;
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::keys::{ZeroizableKeypair, derive_key, derive_nonce};

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct StoredIdentity {
    #[zeroize(skip)]
    public_hex: String,
    private_hex: String,
    #[zeroize(skip)]
    metadata: String,
}

const SALT_LEN: usize = 32;
const SLOT_SIZE: usize = 1024;
const ID_FILE_SIZE: usize = SALT_LEN + 2 * SLOT_SIZE;

pub struct Identity {
    pub keypair: ZeroizableKeypair,
    pub profile_type: String,
}

