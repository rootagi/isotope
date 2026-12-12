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

