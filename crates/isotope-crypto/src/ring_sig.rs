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

