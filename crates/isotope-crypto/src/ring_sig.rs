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
use rand::{rngs::OsRng, RngCore};
use zeroize::{Zeroize, ZeroizeOnDrop};

fn random_scalar() -> Scalar {
    let mut wide = [0u8; 64];
    OsRng.fill_bytes(&mut wide);
    let scalar = Scalar::from_bytes_mod_order_wide(&wide);
    wide.zeroize();
    scalar
}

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
        let secret = random_scalar();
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

/// Sign `message` anonymously on behalf of `ring_public_keys` using `my_private` seed.
///
/// The signer's Ristretto public key (`derive_ring_public_key(my_private)`) MUST appear
/// in `ring_public_keys`; otherwise returns an empty `Vec` (refusing to emit a bogus sig).
pub fn ring_sign(
    message: &[u8],
    my_private: &[u8],
    ring_public_keys: &[Vec<u8>],
) -> Vec<u8> {
    if ring_public_keys.is_empty() || my_private.is_empty() {
        return vec![];
    }

    let kp = RingKeypair::from_seed(my_private);
    let Some(ring_points) = parse_ring_points(ring_public_keys) else {
        return vec![];
    };

    let Some(my_idx) = ring_public_keys
        .iter()
        .position(|pk| pk.as_slice() == kp.public.as_slice())
    else {
        return vec![];
    };

    let n = ring_points.len();
    let domain = compute_ring_domain(message, ring_public_keys);

    let mut responses = vec![Scalar::ZERO; n];
    let mut challenges = vec![Scalar::ZERO; n];

    // Step 1: Random commitment u * G
    let mut u = random_scalar();
    let u_point = u * RISTRETTO_BASEPOINT_POINT;
    let next_idx = (my_idx + 1) % n;
    challenges[next_idx] = hash_to_scalar(&domain, &u_point);

    // Step 2: Simulate all other ring members with random responses
    let mut i = next_idx;
    while i != my_idx {
        responses[i] = random_scalar();
        let l_i = responses[i] * RISTRETTO_BASEPOINT_POINT + challenges[i] * ring_points[i];
        let step_next = (i + 1) % n;
        challenges[step_next] = hash_to_scalar(&domain, &l_i);
        i = step_next;
    }

    // Step 3: Close the ring using the signer's secret scalar
    responses[my_idx] = u - challenges[my_idx] * kp.secret;
    u.zeroize();

    // Wire format: c_0 (32 bytes) || s_0 (32 bytes) || ... || s_{n-1} (32 bytes)
    let mut sig = Vec::with_capacity(32 + n * 32);
    sig.extend_from_slice(&challenges[0].to_bytes());
    for s in &responses {
        sig.extend_from_slice(&s.to_bytes());
    }
    sig
}

/// Verify a Ristretto255 SAG ring signature against `message` and `ring_public_keys`.
pub fn ring_verify(
    message: &[u8],
    signature: &[u8],
    ring_public_keys: &[Vec<u8>],
) -> bool {
    let n = ring_public_keys.len();
    if n == 0 || signature.len() != 32 + n * 32 {
        return false;
    }

    let Some(ring_points) = parse_ring_points(ring_public_keys) else {
        return false;
    };

    let Ok(c0_bytes): Result<[u8; 32], _> = signature[..32].try_into() else {
        return false;
    };
    let Some(c_initial) = Scalar::from_canonical_bytes(c0_bytes).into_option() else {
        return false;
    };

    let domain = compute_ring_domain(message, ring_public_keys);
    let mut curr_c = c_initial;

    for i in 0..n {
        let offset = 32 + i * 32;
        let Ok(s_bytes): Result<[u8; 32], _> = signature[offset..offset + 32].try_into() else {
            return false;
        };
        let Some(s_i) = Scalar::from_canonical_bytes(s_bytes).into_option() else {
            return false;
        };
        let l_i = s_i * RISTRETTO_BASEPOINT_POINT + curr_c * ring_points[i];
        curr_c = hash_to_scalar(&domain, &l_i);
    }

    curr_c == c_initial
}
