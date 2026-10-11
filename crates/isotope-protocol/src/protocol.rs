use serde::{Serialize, Deserialize};
use isotope_crypto::PLAINTEXT_SIZE;
use anyhow::{Result, bail};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha12Rng;
use chrono::{DateTime, Utc};

pub const PROTOCOL_MAJOR: u8 = 6;
pub const PROTOCOL_MINOR: u8 = 1;

#[derive(Serialize, Deserialize)]
pub struct IsotopePacket {
    pub payload: Vec<u8>,
    pub nonce: [u8; 32],
    pub padding: Vec<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum SignalType {
    Duress,
}

