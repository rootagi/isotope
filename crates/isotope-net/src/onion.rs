use rand::rngs::OsRng;
use x25519_dalek::{PublicKey as DhPublicKey, StaticSecret};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, AeadCore, aead::{Aead, KeyInit}};
use anyhow::{Result, bail};

/// Represents a node in an onion circuit.
#[derive(Clone)]
pub struct Hop {
    pub pk: [u8; 32],
    pub addr: String,
}

/// A circuit consists of an ordered list of hops (Entry, Middle, Exit).
pub struct Circuit {
    pub hops: Vec<Hop>,
}

impl Circuit {
    pub fn new(hops: Vec<Hop>) -> Self {
        Self { hops }
    }
}

