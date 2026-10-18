use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{timeout, Duration};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use anyhow::{Result, anyhow, bail};
use chrono::{Local, Utc};
use crossterm::style::Stylize;
use pqcrypto_kyber::kyber1024::*;
use pqcrypto_traits::kem::{Ciphertext, PublicKey, SharedSecret};

use isotope_crypto::Identity;
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};
use isotope_net::{read_packet, write_packet_as_server};
use isotope_crypto::defaults::READ_TIMEOUT_SEC;
use super::state::{
    ClientOut, ServerState, StoredMessage, UserSession, CLIENT_CHANNEL_CAPACITY,
    MAX_MAILBOX_PER_USER, MAX_MAILBOX_TOTAL,
};
use super::handshake::perform_server_handshake;
use super::admin::handle_admin_command;

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

static TUI_STDOUT_SUPPRESSED: AtomicBool = AtomicBool::new(false);

/// Suppress raw stdout logging while the interactive Server Operations TUI owns the terminal.
pub fn set_tui_stdout_suppressed(suppressed: bool) {
    TUI_STDOUT_SUPPRESSED.store(suppressed, AtomicOrdering::Relaxed);
}

pub fn log_event(addr: SocketAddr, icon: &str, title: &str, details: String) {
    if TUI_STDOUT_SUPPRESSED.load(AtomicOrdering::Relaxed) {
        return;
    }
    let time = Local::now().format("%H:%M:%S").to_string().dim();
    println!(
        "{} {} | {} {:<5} | {}",
        time,
        addr.to_string().dim(),
        icon,
        title,
        details
    );
}

