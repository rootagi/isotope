use anyhow::{bail, Result};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    AeadCore, ChaCha20Poly1305, Key, Nonce,
};
use isotope_crypto::e2ee::random_x25519_secret;
use rand::rngs::OsRng;
use x25519_dalek::{PublicKey as DhPublicKey, StaticSecret};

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

/// Builds an onion packet for the given payload and circuit.
///
/// Format: `Ephemeral_PK (32 bytes) || Nonce (12 bytes) || Ciphertext`
/// Each intermediate plaintext is framed as: `1u8 || Next_Hop_Addr_Len (u16 BE) || Next_Hop_Addr || Inner_Layer`
/// Exit plaintext is framed as: `0u8 || Raw_Payload`
pub fn build_onion_packet(payload: Vec<u8>, hops: &[Hop]) -> Result<Vec<u8>> {
    if hops.is_empty() {
        bail!("Circuit must have at least one hop");
    }

    let client_secret = random_x25519_secret();
    let client_public = DhPublicKey::from(&client_secret);

    let mut shared_secrets = Vec::with_capacity(hops.len());
    for hop in hops {
        let node_pk = DhPublicKey::from(hop.pk);
        shared_secrets.push(client_secret.diffie_hellman(&node_pk));
    }

    let mut current_payload = payload;

    for (i, _hop) in hops.iter().enumerate().rev() {
        let shared_secret = &shared_secrets[i];
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ONION_LAYER_KEY_V5");
        hasher.update(shared_secret.as_bytes());
        let key_bytes = hasher.finalize();
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key_bytes.as_bytes()));

        let plaintext = if i == hops.len() - 1 {
            let mut buf = Vec::with_capacity(1 + current_payload.len());
            buf.push(0u8); // Exit marker
            buf.extend_from_slice(&current_payload);
            buf
        } else {
            let next_hop = &hops[i + 1];
            let addr_bytes = next_hop.addr.as_bytes();
            let addr_len = u16::try_from(addr_bytes.len())
                .map_err(|_| anyhow::anyhow!("Next hop address too long"))?;

            let mut buf = Vec::with_capacity(1 + 2 + addr_bytes.len() + current_payload.len());
            buf.push(1u8); // Relay marker
            buf.extend_from_slice(&addr_len.to_be_bytes());
            buf.extend_from_slice(addr_bytes);
            buf.extend_from_slice(&current_payload);
            buf
        };

        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, plaintext.as_ref())
            .map_err(|e| anyhow::anyhow!("Encryption failed at hop {}: {}", i, e))?;

        let mut layer = Vec::with_capacity(12 + ciphertext.len());
        layer.extend_from_slice(nonce.as_slice());
        layer.extend_from_slice(&ciphertext);

        current_payload = layer;
    }

    let mut final_packet = Vec::with_capacity(32 + current_payload.len());
    final_packet.extend_from_slice(client_public.as_bytes());
    final_packet.extend_from_slice(&current_payload);
    Ok(final_packet)
}

/// Peels one layer of an onion packet at a relay or exit node.
///
/// Returns `(Some(next_hop_addr), next_packet_with_ephemeral_pk)` for intermediate relays,
/// or `(None, final_payload)` at the exit node.
pub fn peel_onion_layer(
    packet: &[u8],
    node_secret: &StaticSecret,
) -> Result<(Option<String>, Vec<u8>)> {
    if packet.len() < 32 + 12 + 16 {
        bail!("Onion packet too short");
    }

    let mut eph_pk_bytes = [0u8; 32];
    eph_pk_bytes.copy_from_slice(&packet[..32]);
    let eph_pk = DhPublicKey::from(eph_pk_bytes);

    let shared = node_secret.diffie_hellman(&eph_pk);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ONION_LAYER_KEY_V5");
    hasher.update(shared.as_bytes());
    let key_bytes = hasher.finalize();
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key_bytes.as_bytes()));

    let nonce = Nonce::from_slice(&packet[32..44]);
    let plaintext = cipher
        .decrypt(nonce, &packet[44..])
        .map_err(|_| anyhow::anyhow!("Onion layer decryption failed"))?;

    if plaintext.is_empty() {
        bail!("Empty onion layer plaintext");
    }

    match plaintext[0] {
        0 => Ok((None, plaintext[1..].to_vec())),
        1 => {
            if plaintext.len() < 3 {
                bail!("Truncated relay header");
            }
            let addr_len = u16::from_be_bytes([plaintext[1], plaintext[2]]) as usize;
            if plaintext.len() < 3 + addr_len {
                bail!("Truncated next-hop address");
            }
            let next_addr = std::str::from_utf8(&plaintext[3..3 + addr_len])?.to_string();
            let mut next_packet = Vec::with_capacity(32 + plaintext.len() - (3 + addr_len));
            next_packet.extend_from_slice(&eph_pk_bytes);
            next_packet.extend_from_slice(&plaintext[3 + addr_len..]);
            Ok((Some(next_addr), next_packet))
        }
        tag => bail!("Unknown onion layer tag: {}", tag),
    }
}
