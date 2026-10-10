//! Spontaneous Anonymous Group (SAG) Ring Signatures over Ristretto255.
//!
//! Replaces the earlier broken XOR-hash construction with a true discrete-log
//! Schnorr-style ring signature over `curve25519-dalek` Ristretto255:
//! - Public key: `P_i = x_i * G` (32-byte compressed Ristretto point)
//! - Signing at secret index `pi` closes the challenge ring using `s_pi = u - c_pi * x_pi`
//! - Verification recomputes `L_i = s_i * G + c_i * P_i` and `c_{i+1} = H_s(m || R || L_i)`
//!   and checks `c_n == c_0` in constant time. Forging without a member secret key is
//!   computationally equivalent to solving the discrete logarithm problem in Ristretto255.

use blake3::Hasher;
use curve25519_dalek::{
    constants::RISTRETTO_BASEPOINT_POINT,
    ristretto::{CompressedRistretto, RistrettoPoint},
    scalar::Scalar,
};
use rand::rngs::OsRng;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// A Ristretto255 keypair suitable for SAG ring signatures.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct RingKeypair {
    secret: Scalar,
    #[zeroize(skip)]
    pub public: [u8; 32],
}

impl RingKeypair {
    /// Generate a fresh random Ristretto255 ring keypair.
    pub fn generate() -> Self {
        let secret = Scalar::random(&mut OsRng);
        let public = (secret * RISTRETTO_BASEPOINT_POINT).compress().to_bytes();
        Self { secret, public }
    }

    /// Deterministically derive a Ristretto255 ring keypair from raw private key bytes
    /// (e.g., an Identity's X25519 private key via domain-separated BLAKE3).
    pub fn from_seed(seed: &[u8]) -> Self {
        let mut h = Hasher::new();
        h.update(b"ISOTOPE_RISTRETTO_RING_KEY_V5");
        h.update(seed);
        let mut wide = [0u8; 64];
        h.finalize_xof().fill(&mut wide);
        let secret = Scalar::from_bytes_mod_order_wide(&wide);
        wide.zeroize();
        let public = (secret * RISTRETTO_BASEPOINT_POINT).compress().to_bytes();
        Self { secret, public }
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }
}

/// Derive the canonical 32-byte Ristretto public key corresponding to a private key seed.
pub fn derive_ring_public_key(private_seed: &[u8]) -> Vec<u8> {
    RingKeypair::from_seed(private_seed).public.to_vec()
}

fn hash_to_scalar(domain_hash: &[u8; 32], point: &RistrettoPoint) -> Scalar {
    let mut h = Hasher::new();
    h.update(b"ISOTOPE_SAG_CHALLENGE_V5");
    h.update(domain_hash);
    h.update(point.compress().as_bytes());
    let mut wide = [0u8; 64];
    h.finalize_xof().fill(&mut wide);
    Scalar::from_bytes_mod_order_wide(&wide)
}

fn compute_ring_domain(message: &[u8], ring_public_keys: &[Vec<u8>]) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(b"ISOTOPE_SAG_RING_DOMAIN_V5");
    h.update(&(ring_public_keys.len() as u64).to_be_bytes());
    for pk in ring_public_keys {
        h.update(&(pk.len() as u32).to_be_bytes());
        h.update(pk);
    }
    h.update(message);
    *h.finalize().as_bytes()
}

fn parse_ring_points(ring_public_keys: &[Vec<u8>]) -> Option<Vec<RistrettoPoint>> {
    let mut points = Vec::with_capacity(ring_public_keys.len());
    for pk in ring_public_keys {
        if pk.len() != 32 {
            return None;
        }
        let compressed = CompressedRistretto::from_slice(pk).ok()?;
        let point = compressed.decompress()?;
        points.push(point);
    }
    Some(points)
}

