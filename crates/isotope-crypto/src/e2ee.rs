//! Zero-Knowledge End-to-End Encryption (E2EE) Engine for ISOTOPE v0.1.0.
//!
//! Provides two real cryptographic protocols so the ISOTOPE Hub server NEVER sees plaintext:
//!
//! 1. **Hybrid PQXDH + Double Ratchet** (for Direct Messages):
//!    - Initial key agreement combines X25519 Signed PreKey + One-Time PreKey + Kyber-1024 KEM.
//!    - Ongoing messaging runs a full Signal-style Double Ratchet (DH ratchet + symmetric
//!      BLAKE3 KDF chains + skipped-message key store for out-of-order delivery) with
//!      ChaCha20-Poly1305 AEAD and header AAD binding.
//! 2. **Sender Keys + Epoch Rotation** (for `#channels`):
//!    - Each channel participant creates a signed `SenderKeyDistribution` (32-byte chain key +
//!      Ed25519 signing key + epoch) wrapped pairwise via Double Ratchet to channel peers.
//!    - Messages advance the symmetric chain key per message (forward secrecy) and carry an
//!      Ed25519 signature over `(channel, epoch, iter, ciphertext)` for sender authenticity.
//!    - On member kick/leave or `/rekey`, remaining members rotate to `epoch + 1`.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use pqcrypto_kyber::kyber1024;
use pqcrypto_traits::kem::{Ciphertext as KemCiphertext, PublicKey as KemPublicKey, SharedSecret};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::Zeroize;

const MAX_SKIPPED_KEYS: usize = 256;

fn random_signing_key() -> SigningKey {
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);
    let key = SigningKey::from_bytes(&seed);
    seed.zeroize();
    key
}

pub fn random_x25519_secret() -> X25519Secret {
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);
    let secret = X25519Secret::from(seed);
    seed.zeroize();
    secret
}

/// Public prekey bundle published to the Zero-Knowledge Hub directory so peers can initiate
/// asynchronous hybrid PQXDH + Double Ratchet Direct Messages even while we are offline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreKeyBundle {
    pub handle: String,
    pub identity_verify_key: [u8; 32],
    pub signed_prekey_x25519: [u8; 32],
    pub signed_prekey_sig: Vec<u8>,
    pub kyber_pk: Vec<u8>,
    pub kyber_pk_sig: Vec<u8>,
    pub one_time_prekey: Option<[u8; 32]>,
}

/// Local long-term + medium-term E2EE key material held in memory / encrypted Vault.
pub struct E2eeIdentity {
    pub signing_key: SigningKey,
    pub signed_prekey_secret: X25519Secret,
    pub kyber_pk: kyber1024::PublicKey,
    pub kyber_sk: kyber1024::SecretKey,
    pub one_time_prekeys: HashMap<[u8; 32], X25519Secret>,
}

impl E2eeIdentity {
    /// Generate a fresh Ed25519 + X25519 SPK + Kyber-1024 + 8 One-Time PreKeys bundle.
    pub fn generate() -> Self {
        let signing_key = random_signing_key();
        let signed_prekey_secret = random_x25519_secret();
        let (kyber_pk, kyber_sk) = kyber1024::keypair();
        let mut one_time_prekeys = HashMap::new();
        for _ in 0..8 {
            let sk = random_x25519_secret();
            let pk = X25519Public::from(&sk).to_bytes();
            one_time_prekeys.insert(pk, sk);
        }
        Self {
            signing_key,
            signed_prekey_secret,
            kyber_pk,
            kyber_sk,
            one_time_prekeys,
        }
    }

    pub fn verifying_key_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    /// Export a signed public `PreKeyBundle` safe to publish on an untrusted Hub.
    pub fn export_bundle(&self, handle: &str) -> PreKeyBundle {
        let spk_pub = X25519Public::from(&self.signed_prekey_secret).to_bytes();
        let spk_sig = self.signing_key.sign(&spk_pub).to_bytes().to_vec();
        let kpk_bytes = self.kyber_pk.as_bytes().to_vec();
        let kpk_sig = self.signing_key.sign(&kpk_bytes).to_bytes().to_vec();
        let opk = self.one_time_prekeys.keys().next().copied();

        PreKeyBundle {
            handle: handle.to_string(),
            identity_verify_key: self.verifying_key_bytes(),
            signed_prekey_x25519: spk_pub,
            signed_prekey_sig: spk_sig,
            kyber_pk: kpk_bytes,
            kyber_pk_sig: kpk_sig,
            one_time_prekey: opk,
        }
    }
}

impl PreKeyBundle {
    /// Verify Ed25519 signatures over both the X25519 Signed PreKey and Kyber-1024 PK.
    pub fn verify_signatures(&self) -> Result<()> {
        let vk = VerifyingKey::from_bytes(&self.identity_verify_key)
            .map_err(|_| anyhow!("Invalid Ed25519 identity key"))?;
        let spk_sig = Signature::from_slice(&self.signed_prekey_sig)
            .map_err(|_| anyhow!("Invalid SPK signature bytes"))?;
        vk.verify(&self.signed_prekey_x25519, &spk_sig)
            .map_err(|_| anyhow!("SPK signature verification failed"))?;
        let kpk_sig = Signature::from_slice(&self.kyber_pk_sig)
            .map_err(|_| anyhow!("Invalid Kyber PK signature bytes"))?;
        vk.verify(&self.kyber_pk, &kpk_sig)
            .map_err(|_| anyhow!("Kyber PK signature verification failed"))?;
        Ok(())
    }
}

/// Initial PQXDH handshake header attached to the first Double Ratchet message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqxdhInit {
    pub sender_ephemeral_x25519: [u8; 32],
    pub kyber_ciphertext: Vec<u8>,
    pub used_opk: Option<[u8; 32]>,
}

/// Per-message Double Ratchet header (authenticated via AEAD AAD).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatchetHeader {
    pub dh_pub: [u8; 32],
    pub prev_chain_len: u32,
    pub msg_num: u32,
}

/// Opaque end-to-end encrypted Direct Message envelope transmitted through the Hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatchetEnvelope {
    pub pqxdh: Option<PqxdhInit>,
    pub header: RatchetHeader,
    pub ciphertext: Vec<u8>,
}

/// Active Double Ratchet session state with a specific peer.
pub struct DoubleRatchetSession {
    root_key: [u8; 32],
    dh_self: X25519Secret,
    dh_remote: Option<[u8; 32]>,
    send_chain_key: Option<[u8; 32]>,
    recv_chain_key: Option<[u8; 32]>,
    send_num: u32,
    recv_num: u32,
    prev_send_len: u32,
    skipped: HashMap<([u8; 32], u32), [u8; 32]>,
    pending_pqxdh: Option<PqxdhInit>,
}

impl Drop for DoubleRatchetSession {
    fn drop(&mut self) {
        self.root_key.zeroize();
        if let Some(ref mut k) = self.send_chain_key {
            k.zeroize();
        }
        if let Some(ref mut k) = self.recv_chain_key {
            k.zeroize();
        }
        for (_, mut k) in self.skipped.drain() {
            k.zeroize();
        }
    }
}

impl DoubleRatchetSession {
    /// Initiator (Alice) establishes a PQXDH + Double Ratchet session from Bob's `PreKeyBundle`.
    pub fn init_alice(peer_bundle: &PreKeyBundle) -> Result<Self> {
        peer_bundle.verify_signatures()?;
        let eph_sk = random_x25519_secret();
        let eph_pub = X25519Public::from(&eph_sk).to_bytes();

        let spk_pub = X25519Public::from(peer_bundle.signed_prekey_x25519);
        let dh1 = eph_sk.diffie_hellman(&spk_pub);

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ISOTOPE-V6-PQXDH-ROOT");
        hasher.update(dh1.as_bytes());

        if let Some(opk_bytes) = peer_bundle.one_time_prekey {
            let opk_pub = X25519Public::from(opk_bytes);
            let dh2 = eph_sk.diffie_hellman(&opk_pub);
            hasher.update(dh2.as_bytes());
        }

        let kpk = kyber1024::PublicKey::from_bytes(&peer_bundle.kyber_pk)
            .map_err(|_| anyhow!("Invalid peer Kyber-1024 public key"))?;
        let (k_ss, k_ct) = kyber1024::encapsulate(&kpk);
        hasher.update(k_ss.as_bytes());

        let initial_root: [u8; 32] = *hasher.finalize().as_bytes();

        // Perform initial Alice DH ratchet step against Bob's SPK so Alice can send immediately
        let dh_self = random_x25519_secret();
        let dh_out = dh_self.diffie_hellman(&spk_pub);
        let (root_key, send_chain) = kdf_rk(&initial_root, dh_out.as_bytes());

        Ok(Self {
            root_key,
            dh_self,
            dh_remote: Some(peer_bundle.signed_prekey_x25519),
            send_chain_key: Some(send_chain),
            recv_chain_key: None,
            send_num: 0,
            recv_num: 0,
            prev_send_len: 0,
            skipped: HashMap::new(),
            pending_pqxdh: Some(PqxdhInit {
                sender_ephemeral_x25519: eph_pub,
                kyber_ciphertext: k_ct.as_bytes().to_vec(),
                used_opk: peer_bundle.one_time_prekey,
            }),
        })
    }

    /// Responder (Bob) initializes from an incoming `PqxdhInit` attached to Alice's first message.
    pub fn init_bob(local: &mut E2eeIdentity, init: &PqxdhInit) -> Result<Self> {
        let alice_eph = X25519Public::from(init.sender_ephemeral_x25519);
        let dh1 = local.signed_prekey_secret.diffie_hellman(&alice_eph);

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ISOTOPE-V6-PQXDH-ROOT");
        hasher.update(dh1.as_bytes());

        if let Some(opk_pub) = init.used_opk {
            if let Some(opk_sk) = local.one_time_prekeys.remove(&opk_pub) {
                let dh2 = opk_sk.diffie_hellman(&alice_eph);
                hasher.update(dh2.as_bytes());
            } else {
                bail!("Referenced One-Time PreKey already consumed or unknown");
            }
        }

        let ct = kyber1024::Ciphertext::from_bytes(&init.kyber_ciphertext)
            .map_err(|_| anyhow!("Invalid Kyber-1024 ciphertext in PQXDH init"))?;
        let k_ss = kyber1024::decapsulate(&ct, &local.kyber_sk);
        hasher.update(k_ss.as_bytes());

        let initial_root: [u8; 32] = *hasher.finalize().as_bytes();

        // Bob starts with his SPK as his initial ratchet DH keypair
        let dh_self = X25519Secret::from(local.signed_prekey_secret.to_bytes());
        Ok(Self {
            root_key: initial_root,
            dh_self,
            dh_remote: None,
            send_chain_key: None,
            recv_chain_key: None,
            send_num: 0,
            recv_num: 0,
            prev_send_len: 0,
            skipped: HashMap::new(),
            pending_pqxdh: None,
        })
    }

    /// Encrypt a plaintext payload under the next sending chain message key.
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<RatchetEnvelope> {
        let ck = self
            .send_chain_key
            .ok_or_else(|| anyhow!("Double Ratchet send chain not initialized"))?;
        let (next_ck, mut msg_key) = kdf_ck(&ck);
        self.send_chain_key = Some(next_ck);

        let header = RatchetHeader {
            dh_pub: X25519Public::from(&self.dh_self).to_bytes(),
            prev_chain_len: self.prev_send_len,
            msg_num: self.send_num,
        };
        self.send_num = self.send_num.saturating_add(1);

        let aad = header_aad(&header);
        let nonce_bytes = derive_msg_nonce(&msg_key, header.msg_num);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&msg_key));
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow!("Double Ratchet AEAD encrypt failed"))?;
        msg_key.zeroize();

        Ok(RatchetEnvelope {
            pqxdh: self.pending_pqxdh.take(),
            header,
            ciphertext,
        })
    }

    /// Decrypt an incoming `RatchetEnvelope`, handling DH ratchet steps and out-of-order messages.
    pub fn decrypt(&mut self, env: &RatchetEnvelope) -> Result<Vec<u8>> {
        // 1. Check skipped-message keys first (out-of-order delivery)
        if let Some(mut mk) = self
            .skipped
            .remove(&(env.header.dh_pub, env.header.msg_num))
        {
            let pt = decrypt_with_key(&mk, &env.header, &env.ciphertext);
            mk.zeroize();
            return pt;
        }

        // 2. If peer rotated their DH public key, skip remaining messages in old chain & DH ratchet
        if self.dh_remote != Some(env.header.dh_pub) {
            self.skip_message_keys(env.header.prev_chain_len)?;
            self.dh_ratchet(env.header.dh_pub)?;
        }

        // 3. Advance receive chain to `env.header.msg_num` (stashing any skipped keys)
        self.skip_message_keys(env.header.msg_num)?;
        let ck = self
            .recv_chain_key
            .ok_or_else(|| anyhow!("Receive chain uninitialized"))?;
        let (next_ck, mut mk) = kdf_ck(&ck);
        self.recv_chain_key = Some(next_ck);
        self.recv_num = self.recv_num.saturating_add(1);

        let pt = decrypt_with_key(&mk, &env.header, &env.ciphertext);
        mk.zeroize();
        pt
    }

    fn skip_message_keys(&mut self, until: u32) -> Result<()> {
        if self.recv_num.saturating_add(MAX_SKIPPED_KEYS as u32) < until {
            bail!("Too many skipped Double Ratchet messages (> {MAX_SKIPPED_KEYS})");
        }
        if let (Some(mut ck), Some(remote_dh)) = (self.recv_chain_key, self.dh_remote) {
            while self.recv_num < until {
                let (next_ck, mk) = kdf_ck(&ck);
                ck = next_ck;
                if self.skipped.len() >= MAX_SKIPPED_KEYS {
                    // Evict an arbitrary old skipped key to bound memory
                    if let Some(first_key) = self.skipped.keys().next().copied() {
                        self.skipped.remove(&first_key);
                    }
                }
                self.skipped.insert((remote_dh, self.recv_num), mk);
                self.recv_num = self.recv_num.saturating_add(1);
            }
            self.recv_chain_key = Some(ck);
        }
        Ok(())
    }

    fn dh_ratchet(&mut self, new_remote_dh: [u8; 32]) -> Result<()> {
        self.prev_send_len = self.send_num;
        self.send_num = 0;
        self.recv_num = 0;
        self.dh_remote = Some(new_remote_dh);

        let remote_pk = X25519Public::from(new_remote_dh);
        let dh_recv = self.dh_self.diffie_hellman(&remote_pk);
        let (rk1, recv_ck) = kdf_rk(&self.root_key, dh_recv.as_bytes());
        self.root_key = rk1;
        self.recv_chain_key = Some(recv_ck);

        self.dh_self = random_x25519_secret();
        let dh_send = self.dh_self.diffie_hellman(&remote_pk);
        let (rk2, send_ck) = kdf_rk(&self.root_key, dh_send.as_bytes());
        self.root_key = rk2;
        self.send_chain_key = Some(send_ck);
        Ok(())
    }
}

fn kdf_rk(rk: &[u8; 32], dh_out: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut h = blake3::Hasher::new_keyed(rk);
    h.update(b"ISOTOPE-V6-DR-RK");
    h.update(dh_out);
    let mut xof = h.finalize_xof();
    let mut new_rk = [0u8; 32];
    let mut ck = [0u8; 32];
    xof.fill(&mut new_rk);
    xof.fill(&mut ck);
    (new_rk, ck)
}

fn kdf_ck(ck: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let mut next_ck = [0u8; 32];
    let mut msg_key = [0u8; 32];
    let mut h1 = blake3::Hasher::new_keyed(ck);
    h1.update(b"ISOTOPE-V6-CK-NEXT");
    next_ck.copy_from_slice(h1.finalize().as_bytes());

    let mut h2 = blake3::Hasher::new_keyed(ck);
    h2.update(b"ISOTOPE-V6-CK-MSG");
    msg_key.copy_from_slice(h2.finalize().as_bytes());
    (next_ck, msg_key)
}

fn derive_msg_nonce(msg_key: &[u8; 32], msg_num: u32) -> [u8; 12] {
    let mut h = blake3::Hasher::new_keyed(msg_key);
    h.update(b"ISOTOPE-V6-NONCE");
    h.update(&msg_num.to_be_bytes());
    let mut n = [0u8; 12];
    n.copy_from_slice(&h.finalize().as_bytes()[..12]);
    n
}

fn header_aad(header: &RatchetHeader) -> [u8; 40] {
    let mut aad = [0u8; 40];
    aad[..32].copy_from_slice(&header.dh_pub);
    aad[32..36].copy_from_slice(&header.prev_chain_len.to_be_bytes());
    aad[36..40].copy_from_slice(&header.msg_num.to_be_bytes());
    aad
}

fn decrypt_with_key(
    msg_key: &[u8; 32],
    header: &RatchetHeader,
    ciphertext: &[u8],
) -> Result<Vec<u8>> {
    let aad = header_aad(header);
    let nonce_bytes = derive_msg_nonce(msg_key, header.msg_num);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(msg_key));
    cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| anyhow!("Double Ratchet AEAD decrypt/auth failed"))
}

// ---------------------------------------------------------------------------
// Sender Keys for Zero-Knowledge Multi-User #channels
// ---------------------------------------------------------------------------

/// Distribution payload sent (pairwise-encrypted) to channel peers when joining or rotating keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SenderKeyDistribution {
    pub channel: String,
    pub sender: String,
    pub epoch: u32,
    pub iteration: u32,
    pub chain_key: [u8; 32],
    pub verify_key: [u8; 32],
}

/// Opaque E2EE channel message forwarded blindly by the Zero-Knowledge Hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SenderKeyMessage {
    pub channel: String,
    pub sender: String,
    pub epoch: u32,
    pub iteration: u32,
    pub ciphertext: Vec<u8>,
    pub signature: Vec<u8>,
}

/// Local sender state for a `#channel` (owns the signing key and ratcheting chain key).
pub struct ChannelSenderKey {
    pub channel: String,
    pub sender: String,
    pub epoch: u32,
    pub iteration: u32,
    chain_key: [u8; 32],
    signing_key: SigningKey,
}

impl Drop for ChannelSenderKey {
    fn drop(&mut self) {
        self.chain_key.zeroize();
    }
}

impl ChannelSenderKey {
    pub fn generate(channel: &str, sender: &str, epoch: u32) -> Self {
        let mut chain_key = [0u8; 32];
        OsRng.fill_bytes(&mut chain_key);
        let signing_key = random_signing_key();
        Self {
            channel: channel.to_string(),
            sender: sender.to_string(),
            epoch,
            iteration: 0,
            chain_key,
            signing_key,
        }
    }

    pub fn distribution(&self) -> SenderKeyDistribution {
        SenderKeyDistribution {
            channel: self.channel.clone(),
            sender: self.sender.clone(),
            epoch: self.epoch,
            iteration: self.iteration,
            chain_key: self.chain_key,
            verify_key: self.signing_key.verifying_key().to_bytes(),
        }
    }

    /// Rotate to `epoch + 1` with fresh CSPRNG chain & signing keys (e.g., after kick/leave).
    pub fn rotate(&mut self) -> SenderKeyDistribution {
        self.chain_key.zeroize();
        OsRng.fill_bytes(&mut self.chain_key);
        self.signing_key = random_signing_key();
        self.epoch = self.epoch.saturating_add(1);
        self.iteration = 0;
        self.distribution()
    }

    /// Encrypt and sign a channel message, ratcheting the chain key forward immediately.
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<SenderKeyMessage> {
        let iter = self.iteration;
        let (next_ck, mut mk) = kdf_ck(&self.chain_key);
        self.chain_key = next_ck;
        self.iteration = self.iteration.saturating_add(1);

        let nonce_bytes = derive_msg_nonce(&mk, iter);
        let aad = sender_key_aad(&self.channel, &self.sender, self.epoch, iter);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&mk));
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow!("SenderKey AEAD encrypt failed"))?;
        mk.zeroize();

        let sig_input = sender_key_sig_input(&aad, &ciphertext);
        let signature = self.signing_key.sign(&sig_input).to_bytes().to_vec();

        Ok(SenderKeyMessage {
            channel: self.channel.clone(),
            sender: self.sender.clone(),
            epoch: self.epoch,
            iteration: iter,
            ciphertext,
            signature,
        })
    }
}

/// Receiver ratchet state for a single remote member in a `#channel`.
pub struct PeerSenderKeyState {
    pub epoch: u32,
    pub iteration: u32,
    chain_key: [u8; 32],
    verify_key: VerifyingKey,
    skipped: HashMap<u32, [u8; 32]>,
}

impl Drop for PeerSenderKeyState {
    fn drop(&mut self) {
        self.chain_key.zeroize();
        for (_, mut k) in self.skipped.drain() {
            k.zeroize();
        }
    }
}

impl PeerSenderKeyState {
    pub fn from_distribution(dist: &SenderKeyDistribution) -> Result<Self> {
        let verify_key = VerifyingKey::from_bytes(&dist.verify_key)
            .map_err(|_| anyhow!("Invalid SenderKey Ed25519 verify key"))?;
        Ok(Self {
            epoch: dist.epoch,
            iteration: dist.iteration,
            chain_key: dist.chain_key,
            verify_key,
            skipped: HashMap::new(),
        })
    }

    pub fn decrypt(&mut self, msg: &SenderKeyMessage) -> Result<Vec<u8>> {
        if msg.epoch != self.epoch {
            bail!(
                "SenderKey epoch mismatch (expected {}, got {})",
                self.epoch,
                msg.epoch
            );
        }
        let aad = sender_key_aad(&msg.channel, &msg.sender, msg.epoch, msg.iteration);
        let sig_input = sender_key_sig_input(&aad, &msg.ciphertext);
        let sig = Signature::from_slice(&msg.signature)
            .map_err(|_| anyhow!("Malformed SenderKey signature"))?;
        self.verify_key
            .verify(&sig_input, &sig)
            .map_err(|_| anyhow!("SenderKey Ed25519 signature verification failed"))?;

        let mut mk = if let Some(k) = self.skipped.remove(&msg.iteration) {
            k
        } else {
            if msg.iteration < self.iteration {
                bail!("Replayed or expired SenderKey iteration {}", msg.iteration);
            }
            if msg.iteration - self.iteration > MAX_SKIPPED_KEYS as u32 {
                bail!("SenderKey skipped iteration gap too large");
            }
            while self.iteration < msg.iteration {
                let (next_ck, skip_mk) = kdf_ck(&self.chain_key);
                self.chain_key = next_ck;
                self.skipped.insert(self.iteration, skip_mk);
                self.iteration = self.iteration.saturating_add(1);
            }
            let (next_ck, current_mk) = kdf_ck(&self.chain_key);
            self.chain_key = next_ck;
            self.iteration = self.iteration.saturating_add(1);
            current_mk
        };

        let nonce_bytes = derive_msg_nonce(&mk, msg.iteration);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&mk));
        let pt = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &msg.ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow!("SenderKey AEAD decrypt failed"));
        mk.zeroize();
        pt
    }
}

fn sender_key_aad(channel: &str, sender: &str, epoch: u32, iter: u32) -> Vec<u8> {
    let mut aad = Vec::with_capacity(channel.len() + sender.len() + 16);
    aad.extend_from_slice(b"ISO-SK6:");
    aad.extend_from_slice(channel.as_bytes());
    aad.push(0);
    aad.extend_from_slice(sender.as_bytes());
    aad.extend_from_slice(&epoch.to_be_bytes());
    aad.extend_from_slice(&iter.to_be_bytes());
    aad
}

fn sender_key_sig_input(aad: &[u8], ciphertext: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(aad);
    h.update(ciphertext);
    *h.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pqxdh_double_ratchet_bidirectional_and_out_of_order() {
        let mut bob_id = E2eeIdentity::generate();
        let bob_bundle = bob_id.export_bundle("bob");

        let mut alice = DoubleRatchetSession::init_alice(&bob_bundle).unwrap();
        let m1 = alice.encrypt(b"hello bob, quantum safe!").unwrap();
        let m2 = alice.encrypt(b"message two (arrives late)").unwrap();
        let m3 = alice.encrypt(b"message three (arrives early)").unwrap();

        let init = m1.pqxdh.as_ref().expect("first message carries PQXDH init");
        let mut bob = DoubleRatchetSession::init_bob(&mut bob_id, init).unwrap();

        // Decrypt m1, then m3 BEFORE m2 (out-of-order!)
        assert_eq!(bob.decrypt(&m1).unwrap(), b"hello bob, quantum safe!");
        assert_eq!(bob.decrypt(&m3).unwrap(), b"message three (arrives early)");
        assert_eq!(bob.decrypt(&m2).unwrap(), b"message two (arrives late)");

        // Replay of m2 must fail (skipped key already consumed!)
        assert!(bob.decrypt(&m2).is_err());

        // Bob replies (triggers DH ratchet step!), then Alice replies (another DH ratchet step!)
        let b1 = bob.encrypt(b"copy that alice, ratcheting back").unwrap();
        assert_eq!(
            alice.decrypt(&b1).unwrap(),
            b"copy that alice, ratcheting back"
        );

        let a4 = alice.encrypt(b"post-compromise secure reply").unwrap();
        assert_eq!(bob.decrypt(&a4).unwrap(), b"post-compromise secure reply");

        // Ensure Hub ciphertext reveals zero plaintext
        assert!(!a4.ciphertext.windows(4).any(|w| w == b"post"));
    }

    #[test]
    fn sender_keys_encrypt_out_of_order_and_epoch_revocation() {
        let mut alice_sk = ChannelSenderKey::generate("ops", "alice", 1);
        let dist = alice_sk.distribution();
        let mut bob_rx = PeerSenderKeyState::from_distribution(&dist).unwrap();

        let c0 = alice_sk.encrypt(b"zero-knowledge channel msg 0").unwrap();
        let c1 = alice_sk.encrypt(b"zero-knowledge channel msg 1").unwrap();

        assert_eq!(
            bob_rx.decrypt(&c1).unwrap(),
            b"zero-knowledge channel msg 1"
        );
        assert_eq!(
            bob_rx.decrypt(&c0).unwrap(),
            b"zero-knowledge channel msg 0"
        );

        // After rotation (e.g., Bob was kicked), Bob cannot decrypt epoch 2
        let _new_dist = alice_sk.rotate();
        let c2 = alice_sk.encrypt(b"secret after bob removed").unwrap();
        assert!(bob_rx.decrypt(&c2).is_err());
    }
}
