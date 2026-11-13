pub mod panic;
pub mod voice;

use isotope_crypto::defaults::HANDSHAKE_TIMEOUT_SEC;
use isotope_crypto::{BehaviorProfile, Identity, NoiseSession, validate_password};
use isotope_net::{
    connect_multi_hop, parse_proxy_chain, parse_target_address, read_packet, write_packet_as_client,
};
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};
use crate::ui::render::draw_ui;
use crate::ui::sync_render::{draw_synced, CursorTracker, ScrollNormalizer};
use crate::ui::widgets::logo::shimmer_frame;
use crate::ui::widgets::palette::PaletteAction;
use crate::ui::widgets::scrollbar::{scrollbar_click_to_offset, ScrollbarClickResult};
use crate::ui::widgets::settings_modal::{step_setting, SETTINGS_COUNT};
use crate::ui::widgets::shortcuts_bar::PendingConfirmKind;
use crate::ui::widgets::toast::ToastLevel;
use crate::ui::widgets::vault_preview::{SafetyVerifyModalState, VaultPreviewState};
use crate::ui::wizards::auth::{run_auth_wizard, AuthOutcome};
use crate::ui::app::{decode_reply_wire_content, encode_reply_wire_content};
use crate::ui::{
    ActiveModal, AppState, ConversationTarget, Focus, MessageKind, SearchScope, Tab, ThemeKind,
};
use isotope_crypto::{
    ring_sign, split_secret, RecoveryShard, RingKeypair, SafetyNumber, TrustState,
};
use isotope_vault::{HiddenVault, TransportKind, DEFAULT_HIDDEN_VAULT_BLOCKS};

use panic::{expand_path, nuke_everything, sanitize_filename, set_panic_hook};
use voice::{decode_voice_frame, encode_voice_frame, simulate_audio_capture};

use anyhow::{bail, Result};
use base64::prelude::*;
use blake3::Hasher;
use chrono::Utc;
use crossterm::{
    cursor,
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    },
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, EndSynchronizedUpdate, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use futures_util::StreamExt;
use pqcrypto_kyber::kyber1024::*;
use pqcrypto_traits::kem::{Ciphertext, PublicKey, SharedSecret};
use rand::Rng;
use ratatui::{backend::CrosstermBackend, Terminal};
use snow::Builder;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use zeroize::Zeroizing;

const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;

/// Commands sent from the UI thread to the background network worker.
enum NetCommand {
    Send(WireMessage),
    ForceRekey,
    Shutdown,
}

/// Events delivered from the background network worker (or demo simulator) to the UI loop.
enum NetEvent {
    Status(String),
    Encryption { level: String, epoch: u64, msgs_until_rekey: u64 },
    Log(String),
    Toast(String, ToastLevel),
    Message(WireMessage),
    Connected { tx: mpsc::Sender<NetCommand> },
    Disconnected,
    RekeyCompleted { epoch: u64 },
    Progress(String, f64),
    TransferComplete(String),
}

struct ActiveDownload {
    name: String,
    expected_hash: [u8; 32],
    total_chunks: u32,
    chunks: HashMap<u32, Vec<u8>>,
}

struct SharedTelemetry {
    tx_bytes: AtomicU64,
    rx_bytes: AtomicU64,
    cover_enabled: AtomicBool,
}

impl SharedTelemetry {
    fn new(cover_enabled: bool) -> Self {
        Self {
            tx_bytes: AtomicU64::new(0),
            rx_bytes: AtomicU64::new(0),
            cover_enabled: AtomicBool::new(cover_enabled),
        }
    }
}

/// Real OS process resident set size (RSS) in MiB.
fn read_process_rss_mb() -> f64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(statm) = fs::read_to_string("/proc/self/statm") {
            if let Some(rss_pages) = statm.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()) {
                return (rss_pages * 4096) as f64 / (1024.0 * 1024.0);
            }
        }
        0.0
    }
    #[cfg(not(target_os = "linux"))]
    {
        0.0
    }
}

fn restore_terminal<W: std::io::Write>(writer: &mut W) {
    let _ = disable_raw_mode();
    let _ = execute!(
        writer,
        EndSynchronizedUpdate,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen,
        cursor::Show
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopExit {
    Quit,
    LockAndSwitchHub,
}

