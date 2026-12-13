use chrono::Utc;
use isotope_crypto::ring_sig::{derive_ring_public_key, ring_sign, ring_verify};
use isotope_crypto::{AnomalyType, BehaviorProfile, Identity, NoiseSession};
use isotope_net::{
    parse_onion_address, parse_proxy_chain, parse_target_address, read_http_message, read_packet,
    write_packet_as_client,
};
use isotope_net::onion::{build_onion_packet, peel_onion_layer, Hop};
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};
use isotope_server::run_with_listener;
use isotope_tui::ui::render::draw_ui;
use isotope_tui::ui::{ActiveModal, AppState, MessageKind, RevealMode, Tab, ThemeKind};
use isotope_vault::{HiddenVault, Vault};
use isotope_crypto::PLAINTEXT_SIZE;
use pqcrypto_kyber::kyber1024::*;
use pqcrypto_traits::kem::{Ciphertext, PublicKey, SharedSecret};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use snow::Builder;
use std::fs;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use x25519_dalek::{PublicKey as DhPublicKey, StaticSecret};

fn unique_tmp(prefix: &str, ext: &str) -> String {
    format!(
        "{}/{}_{}_{}.{}",
        std::env::temp_dir().to_string_lossy(),
        prefix,
        std::process::id(),
        rand::random::<u32>(),
        ext
    )
}

#[test]
fn test_identity_dual_slot_and_distinct_passwords() {
    let path = unique_tmp("isotope_id", "id");
    let pass_ops = "OpsSecret123";
    let pass_casual = "CasualPass456";

    // Reject identical passwords
    assert!(Identity::setup_dual(&path, pass_ops, pass_ops).is_err());

    // Setup valid dual-slot identity
    Identity::setup_dual(&path, pass_ops, pass_casual).expect("Setup failed");

    let id_ops = Identity::load(&path, pass_ops).expect("Failed to load Ops");
    assert_eq!(id_ops.profile_type, "ops");

    let id_casual = Identity::load(&path, pass_casual).expect("Failed to load Casual");
    assert_eq!(id_casual.profile_type, "casual");
    assert_ne!(id_ops.fingerprint(), id_casual.fingerprint());

    assert!(Identity::load(&path, "WrongPass999").is_err());
    let _ = fs::remove_file(&path);
}

#[test]
fn test_packet_serialization_and_oversize_rejection() {
    let msg = WireMessage::Chat {
        id: 42,
        channel: "general".to_string(),
        sender: "Alice".to_string(),
        content: "Hello Quantum World".to_string(),
        timestamp: Utc::now(),
        ttl: None,
    };

    let data = bincode::serialize(&msg).unwrap();
    let packet = IsotopePacket::new(&data).unwrap();
    let wire_bytes = packet.to_bytes().unwrap();
    assert_eq!(wire_bytes.len(), PLAINTEXT_SIZE);

    let restored = IsotopePacket::from_bytes(&wire_bytes).unwrap();
    let restored_msg: WireMessage = bincode::deserialize(&restored.payload).unwrap();
    match restored_msg {
        WireMessage::Chat { id, sender, content, .. } => {
            assert_eq!(id, 42);
            assert_eq!(sender, "Alice");
            assert_eq!(content, "Hello Quantum World");
        }
        _ => panic!("Wrong message type"),
    }

    let huge = vec![0u8; PLAINTEXT_SIZE + 1000];
    assert!(IsotopePacket::new(&huge).is_err());
}

