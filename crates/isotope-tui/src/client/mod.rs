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

pub async fn run(
    address: String,
    username: String,
    peer_fp: String,
    proxy: String,
    identity: String,
    group: String,
    temp: bool,
    direct: bool,
) -> Result<()> {
    set_panic_hook();

    let (host, port) = parse_target_address(&address, direct)?;
    let proxies = if direct {
        vec![]
    } else {
        parse_proxy_chain(&proxy)?
    };

    // Ephemeral mode never touches disk for identity or vault!
    let (id, user_pass, created_duress_pass): (Identity, Option<Zeroizing<String>>, Option<Zeroizing<String>>) =
        if temp {
            (Identity::generate("temp")?, None, None)
        } else {
            let path = Path::new(&identity);
            if path.exists() {
                println!("Enter identity password:");
                let pass = Zeroizing::new(rpassword::read_password()?);
                let loaded_id = Identity::load(&identity, &pass)?;
                (loaded_id, Some(pass), None)
            } else {
                println!("Identity file not found. Creating dual-slot identity.");
                println!("Set REAL password (min 8 chars, 1 uppercase, 1 digit):");
                let pass_ops = Zeroizing::new(rpassword::read_password()?);
                validate_password(&pass_ops)?;
                println!("Set DURESS password (distinct decoy password, same rules):");
                let pass_casual = Zeroizing::new(rpassword::read_password()?);
                validate_password(&pass_casual)?;

                Identity::setup_dual(&identity, &pass_ops, &pass_casual)?;
                println!("Dual-slot identity created. Logging in with REAL profile...");
                let loaded_id = Identity::load(&identity, &pass_ops)?;
                (loaded_id, Some(pass_ops), Some(pass_casual))
            }
        };

    let mut app = AppState::new(
        username.clone(),
        id.fingerprint()[..8.min(id.fingerprint().len())].to_string(),
        group.clone(),
    );
    app.status = "CONNECTING...".to_string();
    app.encryption_level = "NOISE_XX".to_string();
    app.is_direct_mode = direct;
    app.is_temp_mode = temp;
    app.dashboard_state.proxy_hops = proxies.len().max(1);
    app.dashboard_state.tor_status = if direct {
        "DIRECT".to_string()
    } else {
        "CONNECTING".to_string()
    };

    if temp {
        app.add_log("Ephemeral (--temp) mode: zero-trace RAM identity; disk vault disabled.".to_string());
        app.vault_volume_label = "EPHEMERAL (DISABLED)".to_string();
    }

    // Open or initialize dual-region HiddenVault in persistent mode
    let vault_path = "isotope.vault";
    let mut vault: Option<HiddenVault> = if temp {
        None
    } else if let Some(ref pass) = user_pass {
        let opened = if !Path::new(vault_path).exists() {
            if let Some(ref duress) = created_duress_pass {
                // Outer = decoy (duress), Inner = real hidden volume!
                HiddenVault::create(vault_path, duress, pass, DEFAULT_HIDDEN_VAULT_BLOCKS)
            } else {
                // Create standard single vault if identity already existed without a vault
                isotope_vault::Vault::open(vault_path, pass).and_then(|_| HiddenVault::open(vault_path, pass))
            }
        } else {
            HiddenVault::open(vault_path, pass)
        };
        match opened {
            Ok(v) => {
                app.vault_files = v.list_files_with_sizes();
                app.vault_available = true;
                app.vault_volume_label = if v.is_inner() {
                    "HIDDEN VOLUME".to_string()
                } else {
                    "OUTER VOLUME".to_string()
                };
                app.add_log(format!(
                    "Encrypted Vault unlocked ({}, {} files)",
                    app.vault_volume_label,
                    app.vault_files.len()
                ));
                Some(v)
            }
            Err(e) => {
                app.vault_volume_label = "LOCKED".to_string();
                app.add_log(format!("Vault unlock skipped: {}", e));
                None
            }
        }
    } else {
        None
    };

    let telemetry = Arc::new(SharedTelemetry::new(app.settings.cover_traffic));
    let (ev_tx, ev_rx) = mpsc::channel::<NetEvent>(256);

    // Spawn non-blocking background connection & reconnect manager so the TUI never freezes
    let id_arc = Arc::new(id);
    let worker_handle = tokio::spawn(network_worker(
        host,
        port,
        proxies,
        direct,
        username.clone(),
        group.clone(),
        peer_fp,
        id_arc,
        telemetry.clone(),
        ev_tx.clone(),
    ));

    let res = run_tui_loop(
        &mut app,
        &mut vault,
        Some(telemetry),
        ev_tx,
        ev_rx,
        &identity,
    )
    .await;

    worker_handle.abort();
    app.clear_vault_live_preview();
    app.vault_preview = None;
    drop(vault);
    res.map(|_| ())
}

/// Launch a standalone offline showcase of the upgraded Fluid Workspace TUI with simulated
/// peers, channels & DMs, smoothly streaming encrypted messages, Markdown/code blocks,
/// Split-Pane Vault Studio live RAM preview, and live telemetry.
pub async fn run_demo(username: String, group: String) -> Result<()> {
    let _ = run_demo_inner(username, group).await?;
    Ok(())
}

async fn run_demo_inner(username: String, group: String) -> Result<LoopExit> {
    set_panic_hook();

    let id = Identity::generate("demo")?;
    let mut app = AppState::new(
        username.clone(),
        id.fingerprint()[..8].to_string(),
        group.clone(),
    );
    app.is_demo_mode = true;
    app.is_temp_mode = true;
    app.status = "ONLINE".to_string();
    app.encryption_level = "KYBER-1024".to_string();
    app.peers = vec!["Cipher".into(), "Valkyrie".into(), "Nyx".into()];
    app.dashboard_state.rekey_epoch = 3;
    app.dashboard_state.msgs_until_rekey = 84;
    app.dashboard_state.tor_status = "SIMULATED".to_string();
    app.vault_volume_label = "DEMO HIDDEN VOLUME".to_string();
    app.vault_available = true;
    app.vault_files = vec![
        ("kyber-audit-report.md".into(), 48_910),
        ("exfil-coordinates.enc".into(), 14_320),
        ("recovery-shards.bin".into(), 4_096),
    ];
    app.vault_state.select(Some(0));
    app.add_log("ISOTOPE v6.1.0 Fluid Workspace Demo initialized (offline simulation).".into());
    app.add_log("Zero-Knowledge E2EE · Noise_XX + Kyber-1024 + Double Ratchet active (Epoch #3).".into());
    app.add_log("Try Ctrl+K (Switch), Ctrl+F (Search), Ctrl+E (Anon), Ctrl+B (Sidebar), Alt+2 (Vault Studio).".into());
    app.channels = vec![group.clone(), "ops".into(), "cryptography".into()];
    app.active_target = ConversationTarget::Channel(group.clone());

    // Pre-seed a background channel message so unread badge shows immediately
    let bg_id = app.next_local_id;
    app.next_local_id += 1;
    app.add_msg_in_room(
        bg_id,
        "Valkyrie".into(),
        "Ops brief ready: Kyber-1024 ratchet rotated cleanly across 3 relays.".into(),
        MessageKind::Normal,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );

    let (ev_tx, ev_rx) = mpsc::channel::<NetEvent>(256);
    let demo_tx = ev_tx.clone();
    let demo_group = group.clone();
    let demo_handle = tokio::spawn(async move {
        let script = [
            (
                450u64,
                Some("Cipher"),
                1u64,
                "Cipher",
                "Zero-knowledge E2EE tunnel online on **Epoch #3**. Security matrix:\n\n| Layer | Primitive | Status |\n|---|---|---|\n| Transport | `Noise_XX + Kyber-1024` | Active |\n| DM E2EE | `PQXDH + Double Ratchet` | Verified |\n| Anon | `Ristretto255 SAG Ring` | Ready |",
                None,
            ),
            (
                1800u64,
                Some("Valkyrie"),
                2u64,
                "Valkyrie",
                "Verified the GF(256) Shamir polynomial $f(x) = s + \\sum_{i=1}^{k-1} a_i x^i$ and Dual-Region `HiddenVault`.\n```rust\nfn ratchet_pq(chain: &[u8; 32], ss: &[u8], epoch: u64) -> [u8; 32] {\n    let mut h = blake3::Hasher::new();\n    h.update(b\"ISOTOPE_PQ_CHAIN_V6\");\n    h.update(chain);\n    h.update(ss);\n    *h.finalize().as_bytes()\n}\n```",
                None,
            ),
            (
                2200u64,
                Some("Nyx"),
                3u64,
                "Nyx",
                "\x1eREPLY|2|Valkyrie|Verified the GF(256) Shamir polynomial and Dual-Region HiddenVault.\x1eTry **`Ctrl+K`** (Quick Switcher), **`Ctrl+F`** (Inline Search), **`Ctrl+E`** (Anon Ring Mode), **`Ctrl+B`** (Zen Sidebar), or click the quoted reply card above (or press **`g`**) to jump straight to Valkyrie's original message!",
                None,
            ),
            (
                1600u64,
                None,
                4u64,
                "Cipher",
                "Burn-after-reading check: this DM auto-shreds in 90 seconds.",
                Some(90u64),
            ),
        ];

        for (delay_ms, typing_user, id, sender, text, ttl) in script {
            if let Some(u) = typing_user {
                let _ = demo_tx
                    .send(NetEvent::Message(WireMessage::Typing {
                        user: u.to_string(),
                        is_typing: true,
                    }))
                    .await;
            }
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            if let Some(u) = typing_user {
                let _ = demo_tx
                    .send(NetEvent::Message(WireMessage::Typing {
                        user: u.to_string(),
                        is_typing: false,
                    }))
                    .await;
            }
            if let Some(secs) = ttl {
                let _ = demo_tx
                    .send(NetEvent::Message(WireMessage::DirectMessage {
                        id,
                        sender: sender.to_string(),
                        target: "You".to_string(),
                        content: text.to_string(),
                        timestamp: Utc::now(),
                        ttl: Some(secs),
                    }))
                    .await;
            } else {
                let _ = demo_tx
                    .send(NetEvent::Message(WireMessage::Chat {
                        id,
                        channel: demo_group.clone(),
                        sender: sender.to_string(),
                        content: text.to_string(),
                        timestamp: Utc::now(),
                        ttl: None,
                    }))
                    .await;
            }
        }

        tokio::time::sleep(Duration::from_millis(700)).await;
        let _ = demo_tx
            .send(NetEvent::Message(WireMessage::Reaction {
                message_id: 2,
                emoji: "◆".to_string(),
                sender: "Cipher".to_string(),
            }))
            .await;
        let _ = demo_tx
            .send(NetEvent::Message(WireMessage::Reaction {
                message_id: 2,
                emoji: "✓".to_string(),
                sender: "Nyx".to_string(),
            }))
            .await;
    });

    let mut no_vault: Option<HiddenVault> = None;
    let res = run_tui_loop(&mut app, &mut no_vault, None, ev_tx, ev_rx, "").await;
    demo_handle.abort();
    app.clear_vault_live_preview();
    res
}

fn demo_vault_sample_bytes(fname: &str) -> Vec<u8> {
    if fname.ends_with(".md") {
        format!(
            "# Post-Quantum Audit Report ({fname})\n\n\
             - **Transport**: `Noise_XX + Kyber-1024`\n\
             - **DM Layer**: `PQXDH + Double Ratchet`\n\
             - **Vault Volume**: Dual-Region XChaCha20-Poly1305 (Zero-Disk RAM Preview)\n\n\
             ```rust\n\
             fn ratchet_pq(chain: &[u8; 32], ss: &[u8]) -> [u8; 32] {{\n\
                 let mut h = blake3::Hasher::new();\n\
                 h.update(b\"ISOTOPE_PQ_V6\");\n\
                 h.update(chain);\n\
                 h.update(ss);\n\
                 *h.finalize().as_bytes()\n\
             }}\n\
             ```\n"
        )
        .into_bytes()
    } else if fname.ends_with(".bin") {
        // Structured binary header + shard bytes -> auto-opens in Hex Dump mode!
        let mut raw = vec![0x49, 0x53, 0x4F, 0x54, 0x06, 0x01, 0x00, 0xFF];
        for i in 0u8..120 {
            raw.push(i.wrapping_mul(37).wrapping_add(0xA5));
        }
        raw
    } else {
        format!(
            "ISOTOPE ENCRYPTED PAYLOAD: {fname}\n\
             COORD: 64.1466 N, 21.9426 W\n\
             RELAY: 3-hop Onion Circuit Verified\n\
             STATUS: Decrypted strictly in zeroized RAM\n"
        )
        .into_bytes()
    }
}

/// Synchronize the Split-Pane Vault Studio right-pane live RAM preview whenever the
/// selected Vault file changes. Automatically zeroizes previous RAM buffers on Drop.
fn sync_vault_live_preview(app: &mut AppState, vault: &mut Option<HiddenVault>) {
    if app.current_tab != Tab::Vault {
        if app.vault_live_preview.is_some() {
            app.clear_vault_live_preview();
        }
        return;
    }
    let selected = app.selected_vault_file();
    if selected == app.vault_preview_filename {
        return;
    }
    // Drop & zeroize previous buffer first
    app.vault_live_preview = None;
    app.vault_preview_filename = selected.clone();

    let Some(fname) = selected else {
        return;
    };
    if let Some(v) = vault.as_mut() {
        if let Ok(bytes) = v.read_file(&fname) {
            app.vault_live_preview = Some(VaultPreviewState::new(fname, bytes));
        }
    } else if app.is_demo_mode {
        let bytes = demo_vault_sample_bytes(&fname);
        app.vault_live_preview = Some(VaultPreviewState::new(fname, bytes));
    }
}

