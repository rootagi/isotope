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

/// Shared password validation used by both Identity and Vault so passwords are always compatible.
pub fn validate_password(password: &str) -> Result<()> {
    if password.len() < 8 {
        bail!("Password must be at least 8 characters");
    }
    if !password.chars().any(|c| c.is_uppercase()) {
        bail!("Password must contain an uppercase letter");
    }
    if !password.chars().any(|c| c.is_numeric()) {
        bail!("Password must contain a number");
    }
    Ok(())
}

