use anyhow::{bail, Context, Result};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use base64::prelude::*;
use blake3::Hasher;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305,
};
use serde::{Deserialize, Serialize};
use snow::Builder;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::keys::{derive_key, derive_nonce, ZeroizableKeypair};

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct StoredIdentity {
    #[zeroize(skip)]
    public_hex: String,
    private_hex: String,
    #[zeroize(skip)]
    metadata: String,
}

const SALT_LEN: usize = 32;
const SLOT_SIZE: usize = 1024;
const ID_FILE_SIZE: usize = SALT_LEN + 2 * SLOT_SIZE;

pub struct Identity {
    pub keypair: ZeroizableKeypair,
    pub profile_type: String,
}

impl Identity {
    pub fn generate(profile_type: &str) -> Result<Self> {
        let builder = Builder::new("Noise_XX_25519_ChaChaPoly_BLAKE2b".parse()?);
        let kp = builder.generate_keypair()?;
        Ok(Self {
            keypair: ZeroizableKeypair {
                public: kp.public,
                private: kp.private,
            },
            profile_type: profile_type.to_string(),
        })
    }

    pub fn generate_ephemeral() -> Result<Self> {
        Self::generate("EPHEMERAL")
    }

    pub fn is_duress(&self) -> bool {
        self.profile_type.eq_ignore_ascii_case("CASUAL")
            || self.profile_type.eq_ignore_ascii_case("DURESS")
    }

    pub fn load<P: AsRef<Path>>(path: P, password: &str) -> Result<Self> {
        if !path.as_ref().exists() {
            bail!("Identity file not found");
        }
        let mut file = File::open(&path)?;
        let mut data = vec![0u8; ID_FILE_SIZE];
        file.read_exact(&mut data)
            .context("Identity file corrupt or too short")?;

        let salt = &data[..SALT_LEN];
        let slot1 = &data[SALT_LEN..SALT_LEN + SLOT_SIZE];
        let slot2 = &data[SALT_LEN + SLOT_SIZE..];

        let mut key = derive_key(password, salt)?;
        let cipher = ChaCha20Poly1305::new(&key);
        key.zeroize();

        let nonce_slot1 = derive_nonce(password, salt, 0);
        let nonce_slot2 = derive_nonce(password, salt, 1);

        if let Ok(mut plaintext) = cipher.decrypt(&nonce_slot1, slot1) {
            let len = plaintext.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
            let parsed = serde_json::from_slice::<StoredIdentity>(&plaintext[..len]);
            plaintext.zeroize();
            if let Ok(stored) = parsed {
                return Ok(Self {
                    keypair: ZeroizableKeypair {
                        public: hex::decode(&stored.public_hex)?,
                        private: hex::decode(&stored.private_hex)?,
                    },
                    profile_type: stored.metadata.clone(),
                });
            }
        }

        if let Ok(mut plaintext) = cipher.decrypt(&nonce_slot2, slot2) {
            let len = plaintext.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
            let parsed = serde_json::from_slice::<StoredIdentity>(&plaintext[..len]);
            plaintext.zeroize();
            if let Ok(stored) = parsed {
                return Ok(Self {
                    keypair: ZeroizableKeypair {
                        public: hex::decode(&stored.public_hex)?,
                        private: hex::decode(&stored.private_hex)?,
                    },
                    profile_type: stored.metadata.clone(),
                });
            }
        }

        bail!("Invalid password or corrupted identity file");
    }

    pub fn setup_dual<P: AsRef<Path>>(path: P, pass_ops: &str, pass_casual: &str) -> Result<()> {
        if pass_ops == pass_casual {
            bail!("REAL and DURESS passwords must be distinct so both slots remain reachable");
        }

        let ops_id = Self::generate("ops")?;
        let casual_id = Self::generate("casual")?;

        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);

        let mut key_ops = derive_key(pass_ops, &salt)?;
        let mut key_casual = derive_key(pass_casual, &salt)?;

        let ops_stored = StoredIdentity {
            public_hex: hex::encode(&ops_id.keypair.public),
            private_hex: hex::encode(&ops_id.keypair.private),
            metadata: ops_id.profile_type.clone(),
        };
        let mut padded_ops = serde_json::to_vec(&ops_stored)?;
        if padded_ops.len() > 1008 {
            padded_ops.zeroize();
            key_ops.zeroize();
            key_casual.zeroize();
            bail!("Identity too big");
        }
        padded_ops.resize(1008, 0);

        let cipher_ops = ChaCha20Poly1305::new(&key_ops);
        key_ops.zeroize();
        let nonce_ops = derive_nonce(pass_ops, &salt, 0);

        let ciphertext_ops = cipher_ops
            .encrypt(&nonce_ops, padded_ops.as_slice())
            .map_err(|_| anyhow::anyhow!("Encryption failed"));
        padded_ops.zeroize();
        let ciphertext_ops = ciphertext_ops?;

        let casual_stored = StoredIdentity {
            public_hex: hex::encode(&casual_id.keypair.public),
            private_hex: hex::encode(&casual_id.keypair.private),
            metadata: casual_id.profile_type.clone(),
        };
        let mut padded_casual = serde_json::to_vec(&casual_stored)?;
        if padded_casual.len() > 1008 {
            padded_casual.zeroize();
            key_casual.zeroize();
            bail!("Identity too big");
        }
        padded_casual.resize(1008, 0);

        let cipher_casual = ChaCha20Poly1305::new(&key_casual);
        key_casual.zeroize();
        let nonce_casual = derive_nonce(pass_casual, &salt, 1);

        let ciphertext_casual = cipher_casual
            .encrypt(&nonce_casual, padded_casual.as_slice())
            .map_err(|_| anyhow::anyhow!("Encryption failed"));
        padded_casual.zeroize();
        let ciphertext_casual = ciphertext_casual?;

        let mut file = File::create(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = file.metadata()?.permissions();
            perms.set_mode(0o600);
            file.set_permissions(perms)?;
        }

        file.write_all(&salt)?;
        file.write_all(&ciphertext_ops)?;
        file.write_all(&ciphertext_casual)?;
        file.sync_all()?;

        Ok(())
    }

    pub fn fingerprint(&self) -> String {
        let mut hasher = Hasher::new();
        hasher.update(&self.keypair.public);
        BASE64_STANDARD.encode(hasher.finalize().as_bytes())
    }

    pub fn did(&self) -> String {
        let mut bytes = vec![0xec, 0x01];
        bytes.extend_from_slice(&self.keypair.public);
        let multibase = bs58::encode(bytes).into_string();
        format!("did:key:z{}", multibase)
    }
}
