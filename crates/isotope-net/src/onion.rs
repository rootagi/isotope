use rand::rngs::OsRng;
use x25519_dalek::{PublicKey as DhPublicKey, StaticSecret};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, AeadCore, aead::{Aead, KeyInit}};
use anyhow::{Result, bail};

