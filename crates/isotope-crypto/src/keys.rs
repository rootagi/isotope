use argon2::Argon2;
use chacha20poly1305::{Key, Nonce};
use zeroize::{Zeroize, ZeroizeOnDrop};
use blake3::Hasher;
use anyhow::{Result, bail};

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ZeroizableKeypair {
    #[zeroize(skip)]
    pub public: Vec<u8>,
    pub private: Vec<u8>,
}

