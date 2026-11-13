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

#[allow(clippy::too_many_arguments)]
/// Interactive Big-Logo Client entrypoint: launches the full TUI Welcome / Unlock /
/// Ghost / Shamir Recovery / Encrypted Hub Bookmarks Wizard, then boots the E2EE workspace!
/// Pressing `Ctrl+L` inside the workspace cleanly zeroizes unlocked Vault keys and loops
/// right back to the Big-Logo Auth / Hub Switcher without exiting the process.
pub async fn run_interactive(data_dir: PathBuf) -> Result<()> {
    set_panic_hook();
    let caps = crate::ui::terminal::probe_terminal_caps();

    loop {
        match run_auth_wizard(&data_dir)? {
            AuthOutcome::Quit => return Ok(()),
            AuthOutcome::LaunchDemo => {
                match run_demo_inner("Operative".into(), "general".into()).await? {
                    LoopExit::Quit => return Ok(()),
                    LoopExit::LockAndSwitchHub => continue,
                }
            }
            AuthOutcome::Connect(params) => {
                let (host, port, direct, proxies) = match &params.transport {
                    TransportKind::Direct => {
                        let (h, p) = parse_target_address(&params.address, true)?;
                        (h, p, true, Vec::new())
                    }
                    TransportKind::TorSocks5(proxy_str)
                    | TransportKind::MultiHopChain(proxy_str) => {
                        let (h, p) = parse_target_address(&params.address, false)?;
                        let chain = parse_proxy_chain(proxy_str)?;
                        (h, p, false, chain)
                    }
                };

                let fp = params.identity.fingerprint();
                let mut app = AppState::new(
                    params.username.clone(),
                    fp[..fp.len().min(8)].to_string(),
                    params.channel.clone(),
                );
                app.channels = vec![params.channel.clone()];
                app.active_target = ConversationTarget::Channel(params.channel.clone());
                app.is_direct_mode = direct;
                app.is_temp_mode = params.is_ghost;
                app.transcript_logging = params.transcript_logging;
                app.settings.transcript_logging = params.transcript_logging;
                app.settings.cover_traffic = params.cover_traffic;
                app.frame_telemetry.target_hz = caps.refresh_hz;
                app.dashboard_state.proxy_hops = if direct { 0 } else { proxies.len().max(1) };
                app.dashboard_state.tor_status = if direct {
                    "DIRECT LOCAL".into()
                } else {
                    format!("CONNECTING ({}-HOP TOR)", proxies.len().max(1))
                };

                let mut vault = params.vault;
                if let Some(ref v) = vault {
                    app.vault_available = true;
                    app.vault_volume_label = if params.is_duress {
                        "OUTER VOLUME".into()
                    } else {
                        "HIDDEN VOLUME".into()
                    };
                    app.vault_files = v.list_files_with_sizes();
                } else {
                    app.vault_volume_label = if params.is_ghost {
                        "GHOST RAM-ONLY".into()
                    } else {
                        "LOCKED".into()
                    };
                }

                let telemetry = Arc::new(SharedTelemetry::new(app.settings.cover_traffic));
                let (ev_tx, ev_rx) = mpsc::channel::<NetEvent>(256);
                let id_arc = Arc::new(params.identity);
                let id_path_str = params
                    .data_dir
                    .join("isotope.id")
                    .to_string_lossy()
                    .to_string();

                let worker_handle = tokio::spawn(network_worker(
                    host,
                    port,
                    proxies,
                    direct,
                    params.username.clone(),
                    params.channel.clone(),
                    params.peer_fingerprint,
                    id_arc,
                    telemetry.clone(),
                    ev_tx.clone(),
                ));

                crate::ui::terminal::push_kitty_keyboard(&caps);
                let res = run_tui_loop(
                    &mut app,
                    &mut vault,
                    Some(telemetry),
                    ev_tx,
                    ev_rx,
                    &id_path_str,
                )
                .await;
                crate::ui::terminal::pop_kitty_keyboard();
                worker_handle.abort();

                // Explicitly zeroize all unlocked Vault keys & decrypted RAM previews
                app.clear_vault_live_preview();
                app.vault_preview = None;
                drop(vault);

                match res? {
                    LoopExit::Quit => return Ok(()),
                    LoopExit::LockAndSwitchHub => continue,
                }
            }
        }
    }
}

