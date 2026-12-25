pub mod panic;
pub mod voice;

use crate::ui::app::{decode_reply_wire_content, encode_reply_wire_content};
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
use crate::ui::{
    ActiveModal, AppState, ConversationTarget, Focus, MessageKind, SearchScope, Tab, ThemeKind,
};
use isotope_crypto::defaults::HANDSHAKE_TIMEOUT_SEC;
use isotope_crypto::{
    ring_sign, split_secret, RecoveryShard, RingKeypair, SafetyNumber, TrustState,
};
use isotope_crypto::{validate_password, BehaviorProfile, Identity, NoiseSession};
use isotope_net::{
    connect_multi_hop, parse_proxy_chain, parse_target_address, read_packet, write_packet_as_client,
};
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};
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
    Encryption {
        level: String,
        epoch: u64,
        msgs_until_rekey: u64,
    },
    Log(String),
    Toast(String, ToastLevel),
    Message(WireMessage),
    Connected {
        tx: mpsc::Sender<NetCommand>,
    },
    Disconnected,
    RekeyCompleted {
        epoch: u64,
    },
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
            if let Some(rss_pages) = statm
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u64>().ok())
            {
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
    let (id, user_pass, created_duress_pass): (
        Identity,
        Option<Zeroizing<String>>,
        Option<Zeroizing<String>>,
    ) = if temp {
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
        app.add_log(
            "Ephemeral (--temp) mode: zero-trace RAM identity; disk vault disabled.".to_string(),
        );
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
                isotope_vault::Vault::open(vault_path, pass)
                    .and_then(|_| HiddenVault::open(vault_path, pass))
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
    app.add_log("ISOTOPE v0.1.0 Fluid Workspace Demo initialized (offline simulation).".into());
    app.add_log(
        "Zero-Knowledge E2EE · Noise_XX + Kyber-1024 + Double Ratchet active (Epoch #3).".into(),
    );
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

#[allow(clippy::too_many_arguments)]
async fn network_worker(
    host: String,
    port: u16,
    proxies: Vec<SocketAddr>,
    direct: bool,
    username: String,
    group: String,
    peer_fp: String,
    id: Arc<Identity>,
    telemetry: Arc<SharedTelemetry>,
    ev_tx: mpsc::Sender<NetEvent>,
) {
    let mut retry_count: u32 = 0;

    loop {
        if retry_count > 0 {
            let delay = std::cmp::min(10, retry_count * 2) as u64;
            let _ = ev_tx
                .send(NetEvent::Status(format!("RETRYING ({}s)", delay)))
                .await;
            let _ = ev_tx
                .send(NetEvent::Log(format!("Reconnecting in {}s...", delay)))
                .await;
            tokio::time::sleep(Duration::from_secs(delay)).await;
        }

        let _ = ev_tx.send(NetEvent::Status("CONNECTING...".into())).await;

        let mut stream = if direct {
            match TcpStream::connect((host.as_str(), port)).await {
                Ok(s) => s,
                Err(e) => {
                    let _ = ev_tx
                        .send(NetEvent::Log(format!("Direct connect failed: {}", e)))
                        .await;
                    retry_count += 1;
                    continue;
                }
            }
        } else {
            match connect_multi_hop(&proxies, &host, port).await {
                Ok(s) => s,
                Err(e) => {
                    let _ = ev_tx
                        .send(NetEvent::Log(format!("SOCKS5 connect failed: {}", e)))
                        .await;
                    retry_count += 1;
                    continue;
                }
            }
        };

        let _ = ev_tx.send(NetEvent::Status("HANDSHAKING...".into())).await;

        let builder = match Builder::new("Noise_XX_25519_ChaChaPoly_BLAKE2b".parse().unwrap())
            .local_private_key(&id.keypair.private)
            .and_then(|b| b.build_initiator())
        {
            Ok(h) => h,
            Err(e) => {
                let _ = ev_tx
                    .send(NetEvent::Log(format!("Noise init failed: {}", e)))
                    .await;
                retry_count += 1;
                continue;
            }
        };
        let mut handshake = builder;
        let mut buf = vec![0u8; 65535];

        let hs_res: Result<()> = async {
            let len = handshake.write_message(&[], &mut buf)?;
            write_packet_as_client(&mut stream, &buf[..len]).await?;
            let msg = timeout(
                Duration::from_secs(HANDSHAKE_TIMEOUT_SEC),
                read_packet(&mut stream),
            )
            .await??;
            handshake.read_message(&msg, &mut buf)?;
            let len = handshake.write_message(&[], &mut buf)?;
            write_packet_as_client(&mut stream, &buf[..len]).await?;
            Ok(())
        }
        .await;

        if let Err(e) = hs_res {
            let _ = ev_tx
                .send(NetEvent::Log(format!("Noise handshake error: {}", e)))
                .await;
            retry_count += 1;
            continue;
        }

        let session = match NoiseSession::new(handshake) {
            Ok(s) => Arc::new(Mutex::new(s)),
            Err(e) => {
                let _ = ev_tx
                    .send(NetEvent::Log(format!("Session init error: {}", e)))
                    .await;
                retry_count += 1;
                continue;
            }
        };

        // Pin server static public key fingerprint (MITM protection)
        let server_fp = {
            let Ok(lock) = session.lock() else {
                retry_count += 1;
                continue;
            };
            let Some(remote) = lock.transport.get_remote_static() else {
                retry_count += 1;
                continue;
            };
            let mut h = Hasher::new();
            h.update(remote);
            BASE64_STANDARD.encode(h.finalize().as_bytes())
        };

        if server_fp != peer_fp {
            let _ = ev_tx
                .send(NetEvent::Log(format!(
                    "CRITICAL: Server fingerprint mismatch! Expected {}, got {}",
                    &peer_fp[..peer_fp.len().min(12)],
                    &server_fp[..server_fp.len().min(12)]
                )))
                .await;
            let _ = ev_tx
                .send(NetEvent::Toast(
                    "Fingerprint mismatch — possible MITM!".into(),
                    ToastLevel::Error,
                ))
                .await;
            retry_count += 1;
            continue;
        }

        let _ = ev_tx
            .send(NetEvent::Status("KYBER-1024 KEM...".into()))
            .await;

        let pq_res: Result<()> = async {
            let wire_buf = timeout(
                Duration::from_secs(HANDSHAKE_TIMEOUT_SEC),
                read_packet(&mut stream),
            )
            .await??;
            let decrypted = session
                .lock()
                .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?
                .decrypt(&wire_buf)?;
            let packet = IsotopePacket::from_bytes(&decrypted)?;
            match bincode::deserialize(&packet.payload) {
                Ok(WireMessage::PQInit { public_key }) => {
                    if public_key.len() != pqcrypto_kyber::kyber1024::public_key_bytes() {
                        bail!("Invalid Kyber-1024 public key length: {}", public_key.len());
                    }
                    let pk = PublicKey::from_bytes(&public_key)
                        .map_err(|e| anyhow::anyhow!("Invalid Kyber PK: {}", e))?;
                    let (ss, ct) = encapsulate(&pk);
                    let pq_msg = WireMessage::PQFinish {
                        ciphertext: ct.as_bytes().to_vec(),
                    };
                    let data = bincode::serialize(&pq_msg)?;
                    let pkt = IsotopePacket::new(&data)?;
                    let enc = session
                        .lock()
                        .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?
                        .encrypt(&pkt.to_bytes()?)?;
                    write_packet_as_client(&mut stream, &enc).await?;
                    session
                        .lock()
                        .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?
                        .upgrade_to_pq(ss.as_bytes(), true);
                    Ok(())
                }
                _ => bail!("Expected PQInit"),
            }
        }
        .await;

        if let Err(e) = pq_res {
            let _ = ev_tx
                .send(NetEvent::Log(format!("Kyber-1024 KEM failed: {}", e)))
                .await;
            retry_count += 1;
            continue;
        }

        // Send Join
        let join_msg = WireMessage::Join {
            username: username.clone(),
            did: id.did(),
            group: group.clone(),
        };
        let join_ok: Result<()> = async {
            let data = bincode::serialize(&join_msg)?;
            let pkt = IsotopePacket::new(&data)?;
            let enc = session
                .lock()
                .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?
                .encrypt(&pkt.to_bytes()?)?;
            write_packet_as_client(&mut stream, &enc).await?;
            Ok(())
        }
        .await;

        if let Err(e) = join_ok {
            let _ = ev_tx
                .send(NetEvent::Log(format!("Join failed: {}", e)))
                .await;
            retry_count += 1;
            continue;
        }

        retry_count = 0;
        let _ = ev_tx
            .send(NetEvent::Encryption {
                level: "KYBER-1024".into(),
                epoch: 1,
                msgs_until_rekey: isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD,
            })
            .await;
        let _ = ev_tx.send(NetEvent::Status("ONLINE".into())).await;
        let _ = ev_tx
            .send(NetEvent::Log(
                "Quantum shield established (Noise_XX + Kyber-1024).".into(),
            ))
            .await;
        let _ = ev_tx
            .send(NetEvent::Toast(
                "Connected · Kyber-1024 active".into(),
                ToastLevel::Success,
            ))
            .await;

        let (mut reader, mut writer) = stream.into_split();
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<NetCommand>(256);
        let _ = ev_tx.send(NetEvent::Connected { tx: cmd_tx.clone() }).await;

        // Shared pending Kyber secret key for in-flight rekey
        let pending_rekey_sk: Arc<Mutex<Option<SecretKey>>> = Arc::new(Mutex::new(None));
        let (rekey_ack_tx, mut rekey_ack_rx) = mpsc::channel::<Vec<u8>>(8);

        // Heartbeat task
        let hb_tx = cmd_tx.clone();
        let hb_handle = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                if hb_tx
                    .send(NetCommand::Send(WireMessage::Heartbeat))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        // Cover traffic task (aborted cleanly on disconnect + respects live settings toggle)
        let cover_tx = cmd_tx.clone();
        let cover_tel = telemetry.clone();
        let cover_handle = tokio::spawn(async move {
            loop {
                let interval = rand::thread_rng().gen_range(2..8);
                tokio::time::sleep(Duration::from_secs(interval)).await;
                if !cover_tel.cover_enabled.load(Ordering::Relaxed) {
                    continue;
                }
                let noise: Vec<u8> = (0..256).map(|_| rand::thread_rng().gen()).collect();
                if cover_tx
                    .send(NetCommand::Send(WireMessage::Dummy { noise }))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        // Automatic PQ Rekey watchdog (C2: rotates every 100 msgs or 5 min)
        let rekey_sess = session.clone();
        let rekey_tx = cmd_tx.clone();
        let rekey_handle = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let needs = rekey_sess.lock().map(|l| l.needs_rekey()).unwrap_or(false);
                if needs {
                    if rekey_tx.send(NetCommand::ForceRekey).await.is_err() {
                        break;
                    }
                }
            }
        });

        // Reader task
        let sess_read = session.clone();
        let read_ev_tx = ev_tx.clone();
        let read_tel = telemetry.clone();
        let read_sk = pending_rekey_sk.clone();
        let reader_handle = tokio::spawn(async move {
            loop {
                let Ok(wire) = read_packet(&mut reader).await else {
                    break;
                };
                read_tel
                    .rx_bytes
                    .fetch_add(wire.len() as u64, Ordering::Relaxed);

                let (plain, epoch, remaining) = {
                    let Ok(mut lock) = sess_read.lock() else {
                        break;
                    };
                    match lock.decrypt(&wire) {
                        Ok(p) => (p, lock.rekey_epoch, lock.messages_until_rekey()),
                        Err(_) => break, // Fatal AEAD tamper/desync -> reconnect
                    }
                };

                let Ok(pkt) = IsotopePacket::from_bytes(&plain) else {
                    continue;
                };
                let Ok(msg) = bincode::deserialize::<WireMessage>(&pkt.payload) else {
                    continue;
                };

                match msg {
                    WireMessage::Heartbeat | WireMessage::Dummy { .. } => {}
                    WireMessage::PQRekeyFinish { ciphertext } => {
                        let sk_opt = read_sk.lock().ok().and_then(|mut g| g.take());
                        if let Some(sk) = sk_opt {
                            if let Ok(ct) = Ciphertext::from_bytes(&ciphertext) {
                                let ss = decapsulate(&ct, &sk);
                                let ss_bytes = ss.as_bytes().to_vec();
                                let new_epoch = {
                                    let Ok(mut lock) = sess_read.lock() else {
                                        break;
                                    };
                                    // Immediately upgrade client RX so next server packet decrypts cleanly
                                    lock.upgrade_pq_rx(&ss_bytes, true);
                                    lock.rekey_epoch
                                };
                                // Instruct writer to send PQRekeyAck under old TX, then upgrade client TX
                                let _ = rekey_ack_tx.send(ss_bytes).await;
                                let _ = read_ev_tx
                                    .send(NetEvent::RekeyCompleted { epoch: new_epoch })
                                    .await;
                            }
                        }
                    }
                    other => {
                        let _ = read_ev_tx
                            .send(NetEvent::Encryption {
                                level: "KYBER-1024".into(),
                                epoch,
                                msgs_until_rekey: remaining,
                            })
                            .await;
                        if read_ev_tx.send(NetEvent::Message(other)).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });

        // Writer task
        let sess_write = session.clone();
        let write_tel = telemetry.clone();
        let write_sk = pending_rekey_sk.clone();
        let mut shutdown_requested = false;
        let writer_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    Some(ss_bytes) = rekey_ack_rx.recv() => {
                        if let Ok(data) = bincode::serialize(&WireMessage::PQRekeyAck) {
                            if let Ok(pkt) = IsotopePacket::new(&data) {
                                if let Ok(bytes) = pkt.to_bytes() {
                                    let enc = {
                                        let Ok(mut lock) = sess_write.lock() else { break };
                                        let r = lock.encrypt(&bytes);
                                        if r.is_ok() {
                                            lock.upgrade_pq_tx(&ss_bytes, true);
                                        }
                                        r
                                    };
                                    if let Ok(enc_bytes) = enc {
                                        write_tel.tx_bytes.fetch_add(enc_bytes.len() as u64, Ordering::Relaxed);
                                        if write_packet_as_client(&mut writer, &enc_bytes).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    cmd_opt = cmd_rx.recv() => {
                        let Some(cmd) = cmd_opt else { break };
                        match cmd {
                            NetCommand::Shutdown => {
                                shutdown_requested = true;
                                break;
                            }
                            NetCommand::ForceRekey => {
                                let can_start = write_sk.lock().map(|g| g.is_none()).unwrap_or(false);
                                if !can_start {
                                    continue;
                                }
                                let (pk, sk) = keypair();
                                if let Ok(mut guard) = write_sk.lock() {
                                    *guard = Some(sk);
                                }
                                let msg = WireMessage::PQRekey {
                                    public_key: pk.as_bytes().to_vec(),
                                };
                                if let Ok(data) = bincode::serialize(&msg) {
                                    if let Ok(pkt) = IsotopePacket::new(&data) {
                                        if let Ok(bytes) = pkt.to_bytes() {
                                            let enc = {
                                                let Ok(mut lock) = sess_write.lock() else { break };
                                                lock.encrypt(&bytes)
                                            };
                                            if let Ok(enc_bytes) = enc {
                                                write_tel.tx_bytes.fetch_add(enc_bytes.len() as u64, Ordering::Relaxed);
                                                if write_packet_as_client(&mut writer, &enc_bytes).await.is_err() {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            NetCommand::Send(msg) => {
                                if let Ok(data) = bincode::serialize(&msg) {
                                    if let Ok(pkt) = IsotopePacket::new(&data) {
                                        if let Ok(bytes) = pkt.to_bytes() {
                                            let enc = {
                                                let Ok(mut lock) = sess_write.lock() else { break };
                                                lock.encrypt(&bytes)
                                            };
                                            if let Ok(enc_bytes) = enc {
                                                write_tel.tx_bytes.fetch_add(enc_bytes.len() as u64, Ordering::Relaxed);
                                                if write_packet_as_client(&mut writer, &enc_bytes).await.is_err() {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            shutdown_requested
        });

        let mut reader_h = reader_handle;
        let mut writer_h = writer_handle;

        let clean_exit = tokio::select! {
            _ = &mut reader_h => {
                writer_h.abort();
                false
            }
            res = &mut writer_h => {
                reader_h.abort();
                res.unwrap_or(false)
            }
        };

        hb_handle.abort();
        cover_handle.abort();
        rekey_handle.abort();

        let _ = ev_tx.send(NetEvent::Disconnected).await;
        if clean_exit {
            break;
        }
        retry_count += 1;
    }
}

async fn run_tui_loop(
    app: &mut AppState,
    vault: &mut Option<HiddenVault>,
    telemetry: Option<Arc<SharedTelemetry>>,
    ev_tx: mpsc::Sender<NetEvent>,
    mut ev_rx: mpsc::Receiver<NetEvent>,
    identity_path: &str,
) -> Result<LoopExit> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut cursor_tracker = CursorTracker::default();
    let mut scroll_norm = ScrollNormalizer::new();
    let mut event_stream = EventStream::new();

    let mut net_tx: Option<mpsc::Sender<NetCommand>> = None;
    let mut upload_queue: HashMap<u32, PathBuf> = HashMap::new();
    let mut download_whitelist: HashSet<u32> = HashSet::new();
    let mut pending_offers: HashMap<u32, (String, String, [u8; 32])> = HashMap::new();
    let mut active_downloads: HashMap<u32, ActiveDownload> = HashMap::new();

    let mut behavior = BehaviorProfile::new();
    behavior.start_session();

    let mut last_activity = Instant::now();
    let mut last_typing_sent = Instant::now() - Duration::from_secs(10);
    let mut last_telemetry_at = Instant::now();
    let mut last_tx_bytes = 0u64;
    let mut last_rx_bytes = 0u64;
    let mut last_shimmer = shimmer_frame();

    let mut dirty = true;
    let mut quit = false;
    let mut lock_and_switch = false;
    let mut trigger_panic = false;
    let mut kicked_exit = false;

    // 60 FPS tick for smooth text reveal, animations, and telemetry
    let mut anim_interval = tokio::time::interval(Duration::from_millis(16));
    anim_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut drag_selection = crate::ui::selection::DragSelection::default();

    while !quit {
        if app.mouse_capture_dirty {
            app.mouse_capture_dirty = false;
            if app.settings.mouse_capture {
                let _ = execute!(terminal.backend_mut(), EnableMouseCapture);
            } else {
                let _ = execute!(terminal.backend_mut(), DisableMouseCapture);
            }
        }

        if let Some(ref tel) = telemetry {
            tel.cover_enabled
                .store(app.settings.cover_traffic, Ordering::Relaxed);
        }

        // Keep Split-Pane Vault Studio live RAM preview synced (auto-zeroizes on change/leave!)
        sync_vault_live_preview(app, vault);

        if dirty {
            let mut cursor_pos = None;
            let theme = app.theme;
            draw_synced(&mut terminal, &mut cursor_tracker, None, |f| {
                cursor_pos = draw_ui(f, app);
                drag_selection.capture_buffer(f.buffer_mut());
                if app.settings.auto_copy_select {
                    drag_selection.render_highlight(f.buffer_mut(), &theme);
                }
                if let Some((cx, cy)) = cursor_pos {
                    f.set_cursor_position((cx, cy));
                }
            })?;
            dirty = false;
        }

        tokio::select! {
            biased;

            maybe_ev = event_stream.next() => {
                let Some(Ok(ev)) = maybe_ev else { break };
                last_activity = Instant::now();

                match ev {
                    Event::Resize(_, _) => {
                        dirty = true;
                    }
                    Event::Paste(text) => {
                        if app.active_modal == ActiveModal::None && app.current_tab == Tab::Comms {
                            if app.inline_search_open {
                                app.inline_search_query.push_str(text.trim());
                                let q = app.inline_search_query.clone();
                                app.perform_search(q);
                            } else {
                                app.selected_msg_index = None;
                                app.focus = Focus::Input;
                                app.composer.insert_paste(&text);
                                app.refresh_composer_dropdown();
                            }
                            dirty = true;
                        } else if app.active_modal == ActiveModal::None && app.current_tab == Tab::Vault && app.vault_filter_active {
                            app.vault_filter.push_str(text.trim());
                            app.vault_state.select(Some(0));
                            dirty = true;
                        } else if app.active_modal == ActiveModal::CommandPalette {
                            app.palette.query.push_str(text.trim());
                            app.palette.selected = 0;
                            dirty = true;
                        } else if app.active_modal == ActiveModal::HistorySearch {
                            app.history_search.query.push_str(text.trim());
                            app.history_search.selected = 0;
                            dirty = true;
                        }
                    }
                    Event::Mouse(me) => {
                        if app.settings.auto_copy_select {
                            if let Some(copied) = drag_selection.handle_mouse(me) {
                                app.show_toast(
                                    format!("Copied {} chars to clipboard", copied.chars().count()),
                                    ToastLevel::Success,
                                );
                                dirty = true;
                            } else if drag_selection.active {
                                dirty = true;
                            }
                        }
                        match handle_mouse_event(app, me, &mut scroll_norm) {
                            MouseOutcome::Noop => {}
                            MouseOutcome::Redraw => dirty = true,
                            MouseOutcome::LockAndSwitchHub => {
                                lock_and_switch = true;
                                quit = true;
                            }
                            MouseOutcome::RunCommand(cmd) => {
                                execute_command(
                                    app,
                                    &cmd,
                                    vault,
                                    &net_tx,
                                    &ev_tx,
                                    &mut upload_queue,
                                    &mut download_whitelist,
                                    &mut pending_offers,
                                    &mut behavior,
                                )
                                .await;
                                dirty = true;
                            }
                        }
                    }
                    Event::Key(key) if key.kind == KeyEventKind::Press || key.kind == KeyEventKind::Repeat => {
                        let outcome = handle_key_event(
                            app,
                            key,
                            vault,
                            &net_tx,
                            &ev_tx,
                            &mut upload_queue,
                            &mut download_whitelist,
                            &mut pending_offers,
                            &mut behavior,
                            &mut last_typing_sent,
                        ).await;

                        match outcome {
                            KeyOutcome::Redraw => dirty = true,
                            KeyOutcome::Noop => {}
                            KeyOutcome::Quit => {
                                quit = true;
                            }
                            KeyOutcome::LockAndSwitchHub => {
                                lock_and_switch = true;
                                quit = true;
                            }
                            KeyOutcome::Panic => {
                                trigger_panic = true;
                                quit = true;
                            }
                        }
                    }
                    _ => {}
                }
            }

            Some(net_ev) = ev_rx.recv() => {
                dirty = true;
                match net_ev {
                    NetEvent::Status(s) => {
                        app.status = s;
                    }
                    NetEvent::Encryption { level, epoch, msgs_until_rekey } => {
                        app.encryption_level = level;
                        app.dashboard_state.rekey_epoch = epoch;
                        app.dashboard_state.msgs_until_rekey = msgs_until_rekey;
                    }
                    NetEvent::Log(l) => app.add_log(l),
                    NetEvent::Toast(msg, level) => app.show_toast(msg, level),
                    NetEvent::Connected { tx } => {
                        net_tx = Some(tx);
                        app.dashboard_state.tor_status = if app.is_direct_mode {
                            "DIRECT".into()
                        } else {
                            "CONNECTED".into()
                        };
                    }
                    NetEvent::Disconnected => {
                        net_tx = None;
                        if !app.is_demo_mode {
                            app.status = "RECONNECTING...".into();
                        }
                    }
                    NetEvent::RekeyCompleted { epoch } => {
                        app.dashboard_state.rekey_epoch = epoch;
                        app.dashboard_state.msgs_until_rekey = isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD;
                        app.add_log(format!("Kyber-1024 key rotation complete (Epoch #{})", epoch));
                        app.show_toast(format!("Rekeyed Kyber-1024 · Epoch #{}", epoch), ToastLevel::Success);
                    }
                    NetEvent::Progress(name, pct) => {
                        app.file_progress = Some((name, pct));
                    }
                    NetEvent::TransferComplete(name) => {
                        app.file_progress = None;
                        app.add_msg("SYSTEM".into(), format!("Transfer complete: **{}**", name));
                        app.show_toast(format!("Sent {}", name), ToastLevel::Success);
                    }
                    NetEvent::Message(msg) => {
                        if handle_wire_message(
                            app,
                            msg,
                            &net_tx,
                            &ev_tx,
                            &mut upload_queue,
                            &mut download_whitelist,
                            &mut pending_offers,
                            &mut active_downloads,
                        ).await {
                            kicked_exit = true;
                            quit = true;
                        }
                    }
                }
            }

            _ = anim_interval.tick() => {
                let now = Instant::now();
                app.tick = app.tick.wrapping_add(1);

                // Dead Man's Switch (A2) — respects Settings timeout (0 = disabled)
                if !app.is_demo_mode && app.settings.dead_man_secs > 0 {
                    if last_activity.elapsed() > Duration::from_secs(app.settings.dead_man_secs) {
                        trigger_panic = true;
                        quit = true;
                        continue;
                    }
                }

                // Smooth text reveal advancement (60 FPS when animating)
                if app.tick_reveals(now) {
                    dirty = true;
                }

                // 12 FPS logo shimmer redraw when Hero card is visible
                let cur_shimmer = shimmer_frame();
                if cur_shimmer != last_shimmer {
                    last_shimmer = cur_shimmer;
                    if app.current_tab == Tab::Comms && app.active_room_message_indices().is_empty() {
                        dirty = true;
                    }
                }

                // Expire toasts, double-press banners, typing indicators, TTL messages
                let before_msgs = app.messages.len();
                let had_toast = app.toast.is_some();
                let had_pending = app.pending_confirm.is_some();
                app.expire_transient_ui();
                if app.messages.len() != before_msgs
                    || (had_toast && app.toast.is_none())
                    || (had_pending && app.pending_confirm.is_none())
                {
                    dirty = true;
                }

                // Refresh real OS RSS + measured network throughput + clock once per second
                if last_telemetry_at.elapsed() >= Duration::from_secs(1) {
                    let dt = last_telemetry_at.elapsed().as_secs_f64().max(0.001);
                    last_telemetry_at = now;
                    app.dashboard_state.ram_usage_mb = read_process_rss_mb();

                    if let Some(ref tel) = telemetry {
                        let cur_tx = tel.tx_bytes.load(Ordering::Relaxed);
                        let cur_rx = tel.rx_bytes.load(Ordering::Relaxed);
                        app.dashboard_state.upload_bps = (cur_tx.saturating_sub(last_tx_bytes)) as f64 / dt;
                        app.dashboard_state.download_bps = (cur_rx.saturating_sub(last_rx_bytes)) as f64 / dt;
                        app.dashboard_state.total_tx_bytes = cur_tx;
                        app.dashboard_state.total_rx_bytes = cur_rx;
                        last_tx_bytes = cur_tx;
                        last_rx_bytes = cur_rx;
                    }

                    let anomalies: Vec<String> = behavior
                        .check_anomalies()
                        .into_iter()
                        .map(|a| a.to_string())
                        .collect();
                    if anomalies.len() > app.dashboard_state.anomalies.len() {
                        if let Some(latest) = anomalies.last() {
                            app.add_log(format!("ANOMALY (D1): {}", latest));
                        }
                    }
                    app.dashboard_state.anomalies = anomalies;
                    dirty = true;
                }
            }
        }
    }

    behavior.end_session();

    if trigger_panic {
        if let Some(ref tx) = net_tx {
            let _ = tx
                .send(NetCommand::Send(WireMessage::Signal(SignalType::Duress)))
                .await;
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        restore_terminal(terminal.backend_mut());
        if app.is_demo_mode {
            println!("\n\x1b[33;1m[DEMO] Panic protocol simulated — no files were wiped.\x1b[0m");
        } else {
            println!("\n\x1b[31;1m[!] PANIC PROTOCOL TRIGGERED. SHREDDING LOCAL DATA...\x1b[0m");
            nuke_everything(identity_path);
        }
        return Ok(LoopExit::Quit);
    }

    if let Some(ref tx) = net_tx {
        let _ = tx.send(NetCommand::Shutdown).await;
    }

    restore_terminal(terminal.backend_mut());
    if kicked_exit {
        println!("\n\x1b[31;1m[!] YOU HAVE BEEN KICKED BY AN ADMINISTRATOR.\x1b[0m");
    }
    if lock_and_switch {
        Ok(LoopExit::LockAndSwitchHub)
    } else {
        Ok(LoopExit::Quit)
    }
}

enum KeyOutcome {
    Redraw,
    Noop,
    Quit,
    LockAndSwitchHub,
    Panic,
}

enum MouseOutcome {
    Noop,
    Redraw,
    LockAndSwitchHub,
    RunCommand(String),
}

#[allow(clippy::too_many_arguments)]
async fn handle_key_event(
    app: &mut AppState,
    key: KeyEvent,
    vault: &mut Option<HiddenVault>,
    net_tx: &Option<mpsc::Sender<NetCommand>>,
    ev_tx: &mpsc::Sender<NetEvent>,
    upload_queue: &mut HashMap<u32, PathBuf>,
    download_whitelist: &mut HashSet<u32>,
    pending_offers: &mut HashMap<u32, (String, String, [u8; 32])>,
    behavior: &mut BehaviorProfile,
    last_typing_sent: &mut Instant,
) -> KeyOutcome {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // 1. Global Ctrl+X (Panic Protocol — Double-press by default, Instant toggleable in Settings)
    if key.code == KeyCode::Char('x') && ctrl {
        if !app.settings.panic_double_press || app.request_confirm(PendingConfirmKind::PanicNuke) {
            return KeyOutcome::Panic;
        }
        return KeyOutcome::Redraw;
    }

    // 2. Global Ctrl+C (Double-press Safe Quit)
    if key.code == KeyCode::Char('c') && ctrl {
        if app.request_confirm(PendingConfirmKind::Quit) {
            return KeyOutcome::Quit;
        }
        return KeyOutcome::Redraw;
    }

    // 3. Global Ctrl+L (Lock Vault & Return to Big-Logo Sign-In / Hub Switcher)
    if key.code == KeyCode::Char('l') && ctrl {
        app.clear_vault_live_preview();
        app.vault_preview = None;
        return KeyOutcome::LockAndSwitchHub;
    }

    // 4. Global Ctrl+V / Ctrl+Shift+V clipboard paste
    if (key.code == KeyCode::Char('v') || key.code == KeyCode::Char('V')) && ctrl {
        if let Some(clip) = crate::ui::terminal::read_from_clipboard() {
            if app.active_modal == ActiveModal::None && app.current_tab == Tab::Comms {
                if app.inline_search_open {
                    app.inline_search_query.push_str(clip.trim());
                    let q = app.inline_search_query.clone();
                    app.perform_search(q);
                } else {
                    app.selected_msg_index = None;
                    app.focus = Focus::Input;
                    app.composer.insert_paste(&clip);
                    app.refresh_composer_dropdown();
                }
                return KeyOutcome::Redraw;
            } else if app.active_modal == ActiveModal::None
                && app.current_tab == Tab::Vault
                && app.vault_filter_active
            {
                app.vault_filter.push_str(clip.trim());
                app.vault_state.select(Some(0));
                return KeyOutcome::Redraw;
            } else if app.active_modal == ActiveModal::CommandPalette {
                app.palette.query.push_str(clip.trim());
                app.palette.selected = 0;
                return KeyOutcome::Redraw;
            } else if app.active_modal == ActiveModal::HistorySearch {
                app.history_search.query.push_str(clip.trim());
                app.history_search.selected = 0;
                return KeyOutcome::Redraw;
            }
        }
    }

    // 5. Global Quick Switcher (`Ctrl+K` / `Ctrl+P`), Inline Search (`Ctrl+F`),
    //    History Search (`Ctrl+R`), Settings (`Ctrl+,`), Help (`Ctrl+/` / `F1`),
    //    Message Inspector (`Ctrl+O`), Sidebar Zen Toggle (`Ctrl+B`),
    //    New Room/DM (`Ctrl+N`), Anon Ring Toggle (`Ctrl+E`), TTL Cycle (`Ctrl+T`), Attach (`Ctrl+U`)
    if (key.code == KeyCode::Char('k') || key.code == KeyCode::Char('p')) && ctrl {
        if app.active_modal == ActiveModal::CommandPalette {
            app.active_modal = ActiveModal::None;
        } else {
            app.open_command_palette();
        }
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('f') && ctrl {
        app.active_modal = ActiveModal::None;
        if app.current_tab == Tab::Vault {
            app.vault_filter_active = !app.vault_filter_active;
        } else if app.inline_search_open {
            app.close_inline_search();
        } else {
            app.open_inline_search();
        }
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('r') && ctrl {
        if app.active_modal == ActiveModal::HistorySearch {
            app.active_modal = ActiveModal::None;
        } else {
            app.open_history_search();
        }
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('o') && ctrl {
        app.active_modal = if app.active_modal == ActiveModal::MessageInspect {
            ActiveModal::None
        } else {
            app.inspect_scroll = 0;
            ActiveModal::MessageInspect
        };
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char(',') && ctrl {
        app.active_modal = if app.active_modal == ActiveModal::Settings {
            ActiveModal::None
        } else {
            ActiveModal::Settings
        };
        return KeyOutcome::Redraw;
    }
    if ((key.code == KeyCode::Char('/') || key.code == KeyCode::Char('_')) && ctrl)
        || key.code == KeyCode::F(1)
    {
        app.active_modal = if app.active_modal == ActiveModal::Help {
            ActiveModal::None
        } else {
            app.help_search.clear();
            app.help_scroll = 0;
            ActiveModal::Help
        };
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('b') && ctrl && app.active_modal == ActiveModal::None {
        app.toggle_sidebar();
        app.show_toast(
            format!("Sidebar: {}", app.settings.sidebar_mode.display_name()),
            ToastLevel::Info,
        );
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('e') && ctrl && app.active_modal == ActiveModal::None {
        app.anon_mode = !app.anon_mode;
        app.show_toast(
            if app.anon_mode {
                "Anonymous Ring Mode (Ristretto255 SAG): ON".to_string()
            } else {
                "Anonymous Ring Mode: OFF".to_string()
            },
            if app.anon_mode {
                ToastLevel::Success
            } else {
                ToastLevel::Info
            },
        );
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('t') && ctrl && app.active_modal == ActiveModal::None {
        app.cycle_composer_ttl();
        app.show_toast(
            format!("Self-Destruct TTL: {}", app.composer_ttl_label()),
            ToastLevel::Info,
        );
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('u') && ctrl && app.active_modal == ActiveModal::None {
        app.open_browser(app.current_tab == Tab::Vault);
        return KeyOutcome::Redraw;
    }
    if key.code == KeyCode::Char('n') && ctrl && app.active_modal == ActiveModal::None {
        app.set_tab(Tab::Comms);
        app.inline_search_open = false;
        app.selected_msg_index = None;
        app.focus = Focus::Input;
        app.composer.set_text("/join ");
        app.slash_dropdown.open = false;
        app.show_toast(
            "Type a #channel to join (or /msg @user for DM)",
            ToastLevel::Info,
        );
        return KeyOutcome::Redraw;
    }

    // 6. Active Modal Handling
    match app.active_modal {
        ActiveModal::Settings => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up | KeyCode::Char('k') => {
                    app.settings_selected = if app.settings_selected == 0 {
                        SETTINGS_COUNT - 1
                    } else {
                        app.settings_selected - 1
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    app.settings_selected = (app.settings_selected + 1) % SETTINGS_COUNT;
                }
                KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('l') => {
                    if let Some(msg) = step_setting(app, app.settings_selected, true) {
                        app.show_toast(msg, ToastLevel::Info);
                    }
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    if let Some(msg) = step_setting(app, app.settings_selected, false) {
                        app.show_toast(msg, ToastLevel::Info);
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::Help => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up => app.help_scroll = app.help_scroll.saturating_sub(1),
                KeyCode::Down => app.help_scroll = app.help_scroll.saturating_add(1),
                KeyCode::PageUp => app.help_scroll = app.help_scroll.saturating_sub(8),
                KeyCode::PageDown => app.help_scroll = app.help_scroll.saturating_add(8),
                KeyCode::Backspace => {
                    app.help_search.pop();
                    app.help_scroll = 0;
                }
                KeyCode::Char(c) if !ctrl => {
                    app.help_search.push(c);
                    app.help_scroll = 0;
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::FileBrowser { .. } => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up | KeyCode::Char('k') => app.browser_navigate(true),
                KeyCode::Down | KeyCode::Char('j') => app.browser_navigate(false),
                KeyCode::Enter => {
                    if let Some((path, for_vault)) = app.browser_select() {
                        if for_vault {
                            execute_command(
                                app,
                                &format!("/vault_put {}", path),
                                vault,
                                net_tx,
                                ev_tx,
                                upload_queue,
                                download_whitelist,
                                pending_offers,
                                behavior,
                            )
                            .await;
                        } else {
                            app.composer.set_text(&format!("/send {}", path));
                            app.slash_dropdown.open = false;
                            app.focus = Focus::Input;
                            app.set_tab(Tab::Comms);
                        }
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::CommandPalette => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up => app.palette.move_up(),
                KeyCode::Down => app.palette.move_down(),
                KeyCode::Backspace => {
                    app.palette.query.pop();
                    app.palette.selected = 0;
                }
                KeyCode::Enter => {
                    if let Some(action) = app.palette.confirm() {
                        app.active_modal = ActiveModal::None;
                        match action {
                            PaletteAction::SwitchChannel(ch) => {
                                app.switch_channel(&ch);
                                app.show_toast(format!("Switched to #{ch}"), ToastLevel::Info);
                            }
                            PaletteAction::OpenDirectMessage(peer) => {
                                app.open_dm(&peer);
                                app.show_toast(format!("E2EE DM with @{peer}"), ToastLevel::Info);
                            }
                            PaletteAction::RunCommand(cmd) => {
                                if cmd.ends_with(' ') {
                                    app.set_tab(Tab::Comms);
                                    app.composer.set_text(&cmd);
                                    app.focus = Focus::Input;
                                } else {
                                    execute_command(
                                        app,
                                        &cmd,
                                        vault,
                                        net_tx,
                                        ev_tx,
                                        upload_queue,
                                        download_whitelist,
                                        pending_offers,
                                        behavior,
                                    )
                                    .await;
                                }
                            }
                            PaletteAction::SetTheme(tk) => {
                                app.settings.theme_kind = tk;
                                app.theme = tk.resolve();
                                app.show_toast(
                                    format!("Theme: {}", tk.display_name()),
                                    ToastLevel::Success,
                                );
                            }
                            PaletteAction::OpenVaultFile(fname) => {
                                app.set_tab(Tab::Vault);
                                app.vault_filter.clear();
                                app.vault_filter_active = false;
                                if let Some(pos) =
                                    app.vault_files.iter().position(|(n, _)| n == &fname)
                                {
                                    app.vault_state.select(Some(pos));
                                }
                                app.show_toast(
                                    format!("Previewing {fname} in Vault Studio"),
                                    ToastLevel::Info,
                                );
                            }
                            PaletteAction::VerifyPeer(peer) => {
                                execute_command(
                                    app,
                                    &format!("/verify {peer}"),
                                    vault,
                                    net_tx,
                                    ev_tx,
                                    upload_queue,
                                    download_whitelist,
                                    pending_offers,
                                    behavior,
                                )
                                .await;
                            }
                            PaletteAction::ToggleFpsHud => {
                                let next = !(app.show_fps_hud || app.settings.show_fps_hud);
                                app.show_fps_hud = next;
                                app.settings.show_fps_hud = next;
                                app.show_toast(
                                    format!("Render HUD: {}", if next { "ON" } else { "OFF" }),
                                    ToastLevel::Info,
                                );
                            }
                            PaletteAction::ToggleCoverTraffic => {
                                app.settings.cover_traffic = !app.settings.cover_traffic;
                                app.show_toast(
                                    format!(
                                        "Cover Traffic: {}",
                                        if app.settings.cover_traffic {
                                            "ON"
                                        } else {
                                            "OFF"
                                        }
                                    ),
                                    ToastLevel::Info,
                                );
                            }
                            PaletteAction::ToggleSidebar => {
                                app.toggle_sidebar();
                                app.show_toast(
                                    format!(
                                        "Sidebar: {}",
                                        app.settings.sidebar_mode.display_name()
                                    ),
                                    ToastLevel::Info,
                                );
                            }
                            PaletteAction::SwitchHub => {
                                app.clear_vault_live_preview();
                                app.vault_preview = None;
                                return KeyOutcome::LockAndSwitchHub;
                            }
                        }
                    }
                }
                KeyCode::Char(c) if !ctrl => {
                    app.palette.query.push(c);
                    app.palette.selected = 0;
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::HistorySearch => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up => app.history_search.move_up(),
                KeyCode::Down => app.history_search.move_down(),
                KeyCode::Backspace => {
                    app.history_search.query.pop();
                    app.history_search.selected = 0;
                }
                KeyCode::Enter => {
                    if let Some(item) = app.history_search.selected_item() {
                        app.active_modal = ActiveModal::None;
                        if let Some(idx) = item.message_index {
                            if let Some(m) = app.messages.get(idx) {
                                let target = m.target.clone();
                                app.switch_target(target);
                            }
                            app.selected_msg_index = Some(idx);
                            app.follow_tail = false;
                            app.show_toast(
                                format!("Focused message from {}", item.source),
                                ToastLevel::Info,
                            );
                        } else {
                            app.set_tab(Tab::Comms);
                            app.composer.set_text(&item.text);
                            app.focus = Focus::Input;
                        }
                    }
                }
                KeyCode::Char(c) if !ctrl => {
                    app.history_search.query.push(c);
                    app.history_search.selected = 0;
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::MessageInspect => {
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up | KeyCode::Char('k') => {
                    app.inspect_scroll = app.inspect_scroll.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    app.inspect_scroll = app.inspect_scroll.saturating_add(1);
                }
                KeyCode::PageUp => {
                    app.inspect_scroll = app.inspect_scroll.saturating_sub(8);
                }
                KeyCode::PageDown => {
                    app.inspect_scroll = app.inspect_scroll.saturating_add(8);
                }
                KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('y') => {
                    if let Some(m) = app
                        .selected_msg_index
                        .and_then(|i| app.messages.get(i))
                        .or_else(|| app.messages.last())
                    {
                        let _ = crate::ui::terminal::copy_to_clipboard(&m.content);
                        app.show_toast("Copied raw message to clipboard", ToastLevel::Success);
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::VaultPreview => {
            match key.code {
                KeyCode::Esc => {
                    app.vault_preview = None; // Zeroizes decrypted RAM buffer on Drop!
                    app.active_modal = ActiveModal::None;
                }
                KeyCode::Char('m') | KeyCode::Char('M') => {
                    if let Some(ref mut prev) = app.vault_preview {
                        prev.mode = prev.mode.next();
                        prev.scroll = 0;
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(ref mut prev) = app.vault_preview {
                        prev.scroll = prev.scroll.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let Some(ref mut prev) = app.vault_preview {
                        prev.scroll = prev.scroll.saturating_add(1);
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::SafetyVerify => {
            match key.code {
                KeyCode::Esc => {
                    app.safety_verify = None;
                    app.active_modal = ActiveModal::None;
                }
                KeyCode::Char('v') | KeyCode::Char('V') | KeyCode::Enter => {
                    if let Some(ref mut sv) = app.safety_verify {
                        sv.trust_state = TrustState::Verified;
                        let peer = sv.peer_handle.clone();
                        app.show_toast(
                            format!("Verified @{peer} out-of-band!"),
                            ToastLevel::Success,
                        );
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::PinnedDrawer => {
            let pinned_ids: Vec<u64> = app
                .active_room_pinned_messages()
                .into_iter()
                .map(|(_, m)| m.id)
                .collect();
            match key.code {
                KeyCode::Esc => app.active_modal = ActiveModal::None,
                KeyCode::Up | KeyCode::Char('k') => {
                    app.pinned_drawer_selected = app.pinned_drawer_selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !pinned_ids.is_empty() {
                        app.pinned_drawer_selected =
                            (app.pinned_drawer_selected + 1).min(pinned_ids.len() - 1);
                    }
                }
                KeyCode::Enter => {
                    if let Some(&mid) = pinned_ids.get(app.pinned_drawer_selected) {
                        app.active_modal = ActiveModal::None;
                        if app.jump_to_message_id(mid) {
                            app.show_toast(
                                format!("Jumped to pinned message #{mid}"),
                                ToastLevel::Info,
                            );
                        }
                    } else {
                        app.active_modal = ActiveModal::None;
                    }
                }
                KeyCode::Char('u') | KeyCode::Char('d') => {
                    if let Some(&mid) = pinned_ids.get(app.pinned_drawer_selected) {
                        execute_command(
                            app,
                            &format!("/pin {mid}"),
                            vault,
                            net_tx,
                            ev_tx,
                            upload_queue,
                            download_whitelist,
                            pending_offers,
                            behavior,
                        )
                        .await;
                        if app.pinned_drawer_selected > 0 {
                            app.pinned_drawer_selected -= 1;
                        }
                    }
                }
                _ => return KeyOutcome::Noop,
            }
            return KeyOutcome::Redraw;
        }
        ActiveModal::None => {}
    }

    // 7. Global Tab & Room Switching (`Alt+1/2/3`, `Ctrl+1/2/3`, `Alt+Left/Right`,
    //    `Alt+Up/Down`, `Ctrl+[/]`)
    if alt || ctrl {
        match key.code {
            KeyCode::Char('1') => {
                app.set_tab(Tab::Comms);
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('2') => {
                app.set_tab(Tab::Vault);
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('3') => {
                app.set_tab(Tab::Intel);
                return KeyOutcome::Redraw;
            }
            _ => {}
        }
    }
    if alt {
        match key.code {
            KeyCode::Left => {
                app.prev_tab();
                return KeyOutcome::Redraw;
            }
            KeyCode::Right => {
                app.next_tab();
                return KeyOutcome::Redraw;
            }
            KeyCode::Up => {
                app.step_conversation(false);
                return KeyOutcome::Redraw;
            }
            KeyCode::Down => {
                app.step_conversation(true);
                return KeyOutcome::Redraw;
            }
            _ => {}
        }
    }
    if ctrl {
        match key.code {
            KeyCode::Char('[') => {
                app.step_conversation(false);
                return KeyOutcome::Redraw;
            }
            KeyCode::Char(']') => {
                app.step_conversation(true);
                return KeyOutcome::Redraw;
            }
            _ => {}
        }
    }

    // 8. Split-Pane Vault Studio (`2 VAULT`) Keys
    if app.current_tab == Tab::Vault {
        if app.vault_filter_active {
            match key.code {
                KeyCode::Esc => {
                    app.vault_filter_active = false;
                    if !app.vault_filter.is_empty() {
                        app.vault_filter.clear();
                        app.vault_state.select(Some(0));
                    }
                    return KeyOutcome::Redraw;
                }
                KeyCode::Enter => {
                    app.vault_filter_active = false;
                    return KeyOutcome::Redraw;
                }
                KeyCode::Backspace => {
                    app.vault_filter.pop();
                    app.vault_state.select(Some(0));
                    return KeyOutcome::Redraw;
                }
                KeyCode::Char(c) if !ctrl && !alt => {
                    app.vault_filter.push(c);
                    app.vault_state.select(Some(0));
                    return KeyOutcome::Redraw;
                }
                _ => return KeyOutcome::Noop,
            }
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                app.vault_navigate(true);
                return KeyOutcome::Redraw;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.vault_navigate(false);
                return KeyOutcome::Redraw;
            }
            KeyCode::PageUp => {
                if let Some(ref mut prev) = app.vault_live_preview {
                    prev.scroll = prev.scroll.saturating_sub(6);
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::PageDown => {
                if let Some(ref mut prev) = app.vault_live_preview {
                    prev.scroll = prev.scroll.saturating_add(6);
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('m') | KeyCode::Char('M') => {
                let next_lbl = if let Some(ref mut prev) = app.vault_live_preview {
                    prev.mode = prev.mode.next();
                    prev.scroll = 0;
                    Some(prev.mode.label())
                } else {
                    None
                };
                if let Some(lbl) = next_lbl {
                    app.show_toast(format!("Preview mode: {lbl}"), ToastLevel::Info);
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('/') => {
                app.vault_filter_active = true;
                app.vault_confirm_delete = None;
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('a') => {
                app.vault_confirm_delete = None;
                if app.vault_available && !app.is_demo_mode {
                    app.open_browser(true);
                } else {
                    app.show_toast(
                        "Vault write unavailable in ephemeral/demo mode",
                        ToastLevel::Warning,
                    );
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Enter | KeyCode::Char('e') => {
                app.vault_confirm_delete = None;
                if let Some(name) = app.selected_vault_file() {
                    execute_command(
                        app,
                        &format!("/vault_get {}", name),
                        vault,
                        net_tx,
                        ev_tx,
                        upload_queue,
                        download_whitelist,
                        pending_offers,
                        behavior,
                    )
                    .await;
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('p') | KeyCode::Char('P') => {
                app.vault_confirm_delete = None;
                if let Some(name) = app.selected_vault_file() {
                    execute_command(
                        app,
                        &format!("/preview {}", name),
                        vault,
                        net_tx,
                        ev_tx,
                        upload_queue,
                        download_whitelist,
                        pending_offers,
                        behavior,
                    )
                    .await;
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('.') => {
                app.vault_show_system_files = !app.vault_show_system_files;
                app.vault_confirm_delete = None;
                app.vault_state.select(Some(0));
                app.clear_vault_live_preview();
                app.show_toast(
                    if app.vault_show_system_files {
                        "Showing internal Vault system files (protected)"
                    } else {
                        "Hiding internal Vault system files"
                    },
                    ToastLevel::Info,
                );
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('d') => {
                if let Some(name) = app.selected_vault_file() {
                    if isotope_vault::is_protected_vault_entry(&name) {
                        app.vault_confirm_delete = None;
                        app.show_toast(
                            format!("Protected ISOTOPE system file '{name}' cannot be shredded"),
                            ToastLevel::Error,
                        );
                    } else if app.vault_confirm_delete.as_deref() == Some(name.as_str()) {
                        app.vault_confirm_delete = None;
                        execute_command(
                            app,
                            &format!("/vault_del {}", name),
                            vault,
                            net_tx,
                            ev_tx,
                            upload_queue,
                            download_whitelist,
                            pending_offers,
                            behavior,
                        )
                        .await;
                        app.clear_vault_live_preview();
                    } else {
                        app.vault_confirm_delete = Some(name.clone());
                        app.show_toast(
                            format!("Press 'd' again to shred '{name}' (Esc cancel)"),
                            ToastLevel::Warning,
                        );
                    }
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('?') => {
                app.help_search.clear();
                app.help_scroll = 0;
                app.active_modal = ActiveModal::Help;
                return KeyOutcome::Redraw;
            }
            KeyCode::Esc => {
                if app.vault_confirm_delete.is_some() {
                    app.vault_confirm_delete = None;
                } else if !app.vault_filter.is_empty() {
                    app.vault_filter.clear();
                    app.vault_state.select(Some(0));
                } else {
                    app.set_tab(Tab::Comms);
                }
                return KeyOutcome::Redraw;
            }
            _ => return KeyOutcome::Noop,
        }
    }

    // 9. Intel Tab Keys
    if app.current_tab == Tab::Intel {
        match key.code {
            KeyCode::Char('?') => {
                app.help_search.clear();
                app.help_scroll = 0;
                app.active_modal = ActiveModal::Help;
                return KeyOutcome::Redraw;
            }
            KeyCode::Esc => {
                app.set_tab(Tab::Comms);
                return KeyOutcome::Redraw;
            }
            _ => return KeyOutcome::Noop,
        }
    }

    // 10. COMMS Tab — Inline `Ctrl+F` Search Bar Input Mode
    if app.inline_search_open {
        match key.code {
            KeyCode::Esc => {
                app.close_inline_search();
                return KeyOutcome::Redraw;
            }
            KeyCode::Tab => {
                app.inline_search_scope = app.inline_search_scope.next();
                let q = app.inline_search_query.clone();
                app.perform_search(q);
                return KeyOutcome::Redraw;
            }
            KeyCode::Enter => {
                if app.inline_search_scope == SearchScope::Vault {
                    if let Some(&v_idx) = app
                        .current_match_index
                        .and_then(|ci| app.search_matches.get(ci))
                    {
                        app.inline_search_open = false;
                        app.vault_filter.clear();
                        app.set_tab(Tab::Vault);
                        app.vault_state.select(Some(v_idx));
                    }
                } else if shift {
                    app.prev_match();
                } else {
                    app.next_match();
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Up => {
                app.prev_match();
                return KeyOutcome::Redraw;
            }
            KeyCode::Down => {
                app.next_match();
                return KeyOutcome::Redraw;
            }
            KeyCode::Backspace => {
                app.inline_search_query.pop();
                let q = app.inline_search_query.clone();
                app.perform_search(q);
                return KeyOutcome::Redraw;
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                app.inline_search_query.push(c);
                let q = app.inline_search_query.clone();
                app.perform_search(q);
                return KeyOutcome::Redraw;
            }
            _ => return KeyOutcome::Noop,
        }
    }

    // 11. COMMS Tab — Message Action Mode (active whenever a message is selected in SelectionBox!)
    if let Some(sel_idx) = app.selected_msg_index {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') if !ctrl && !alt => {
                app.select_prev_message();
                return KeyOutcome::Redraw;
            }
            KeyCode::Down | KeyCode::Char('j') if !ctrl && !alt => {
                if !app.select_next_message() {
                    app.focus = Focus::Input;
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('a') if !ctrl && !alt => {
                if let Some(fid) = app.messages.get(sel_idx).and_then(|m| m.file_offer_id) {
                    app.selected_msg_index = None;
                    app.focus = Focus::Input;
                    execute_command(
                        app,
                        &format!("/get {fid}"),
                        vault,
                        net_tx,
                        ev_tx,
                        upload_queue,
                        download_whitelist,
                        pending_offers,
                        behavior,
                    )
                    .await;
                    return KeyOutcome::Redraw;
                }
                return KeyOutcome::Noop;
            }
            KeyCode::Char('e') if !ctrl && !alt => {
                if !app.start_edit_message(sel_idx) {
                    app.show_toast("You can only edit your own messages", ToastLevel::Warning);
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('x') if !ctrl && !alt => {
                let retract_info = app.messages.get(sel_idx).and_then(|m| {
                    let is_own = (m.sender == app.username || m.sender.starts_with("You -> "))
                        && m.kind != MessageKind::System
                        && m.kind != MessageKind::AnonRing;
                    if is_own {
                        let ch_key = match &m.target {
                            ConversationTarget::Channel(ch) => ch.clone(),
                            ConversationTarget::Direct(peer) => format!("@{peer}"),
                        };
                        Some((m.id, ch_key))
                    } else {
                        None
                    }
                });
                if let Some((mid, ch_key)) = retract_info {
                    app.messages.retain(|m| m.id != mid);
                    app.pinned_ids.remove(&mid);
                    app.selected_msg_index = None;
                    app.focus = Focus::Input;
                    if let Some(ref tx) = net_tx {
                        let _ = tx
                            .send(NetCommand::Send(WireMessage::MessageRetract {
                                message_id: mid,
                                channel: ch_key,
                                sender: app.username.clone(),
                            }))
                            .await;
                    }
                    app.show_toast(format!("Retracted message #{mid}"), ToastLevel::Info);
                } else {
                    app.show_toast(
                        "You can only retract your own messages",
                        ToastLevel::Warning,
                    );
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('y') if !ctrl && !alt => {
                if let Some(m) = app.messages.get(sel_idx) {
                    let _ = crate::ui::terminal::copy_to_clipboard(&m.content);
                    app.show_toast("Copied message to clipboard + OSC 52", ToastLevel::Success);
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('r') if !ctrl && !alt => {
                app.set_reply_to_message(sel_idx);
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('g') if !ctrl && !alt => {
                if let Some((parent_id, _, _)) =
                    app.messages.get(sel_idx).and_then(|m| m.reply_to.clone())
                {
                    if app.jump_to_message_id(parent_id) {
                        app.show_toast(
                            format!("Jumped to original message #{parent_id}"),
                            ToastLevel::Info,
                        );
                    } else {
                        app.show_toast(
                            "Original message is no longer in history",
                            ToastLevel::Warning,
                        );
                    }
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('p') if !ctrl && !alt => {
                if let Some(mid) = app.messages.get(sel_idx).map(|m| m.id) {
                    execute_command(
                        app,
                        &format!("/pin {mid}"),
                        vault,
                        net_tx,
                        ev_tx,
                        upload_queue,
                        download_whitelist,
                        pending_offers,
                        behavior,
                    )
                    .await;
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('o') | KeyCode::Enter if !ctrl && !alt => {
                app.inspect_scroll = 0;
                app.active_modal = ActiveModal::MessageInspect;
                return KeyOutcome::Redraw;
            }
            KeyCode::Char('v') if !ctrl && !alt => {
                if let Some(sender) = app.messages.get(sel_idx).map(|m| m.sender.clone()) {
                    let clean_peer = sender
                        .strip_prefix("You -> ")
                        .unwrap_or(&sender)
                        .split_whitespace()
                        .next()
                        .unwrap_or(&sender)
                        .to_string();
                    execute_command(
                        app,
                        &format!("/verify {clean_peer}"),
                        vault,
                        net_tx,
                        ev_tx,
                        upload_queue,
                        download_whitelist,
                        pending_offers,
                        behavior,
                    )
                    .await;
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Esc | KeyCode::Char('i') if !ctrl && !alt => {
                app.selected_msg_index = None;
                app.focus = Focus::Input;
                return KeyOutcome::Redraw;
            }
            // Any other typing key smoothly exits Message Action Mode and starts typing!
            KeyCode::Char(c) if !ctrl && !alt => {
                app.selected_msg_index = None;
                app.focus = Focus::Input;
                app.composer.insert_char(c);
                app.refresh_composer_dropdown();
                return KeyOutcome::Redraw;
            }
            _ => {}
        }
    }

    // 12. COMMS Tab — Unified Slash Command, Room-User Picker & `@mention` Dropdown Navigation
    if app.focus == Focus::Input && app.slash_dropdown.open {
        match key.code {
            KeyCode::Up => {
                app.slash_dropdown.move_up();
                return KeyOutcome::Redraw;
            }
            KeyCode::Down => {
                app.slash_dropdown.move_down();
                return KeyOutcome::Redraw;
            }
            KeyCode::Tab => {
                let current = app.composer.value();
                if let Some((new_text, _)) = app.slash_dropdown.apply_selected(&current) {
                    app.composer.set_text(&new_text);
                    app.refresh_composer_dropdown();
                }
                return KeyOutcome::Redraw;
            }
            KeyCode::Enter if !shift => {
                let current = app.composer.value();
                if let Some((new_text, exec_now)) = app.slash_dropdown.apply_selected(&current) {
                    if !exec_now {
                        app.composer.set_text(&new_text);
                        // Re-evaluate immediately: e.g. selecting `/msg ` automatically opens the room-user picker!
                        app.refresh_composer_dropdown();
                        return KeyOutcome::Redraw;
                    } else {
                        app.composer.clear();
                        app.slash_dropdown.close();
                        if let Some(outcome) = execute_command(
                            app,
                            &new_text,
                            vault,
                            net_tx,
                            ev_tx,
                            upload_queue,
                            download_whitelist,
                            pending_offers,
                            behavior,
                        )
                        .await
                        {
                            return outcome;
                        }
                        return KeyOutcome::Redraw;
                    }
                }
            }
            KeyCode::Esc => {
                app.slash_dropdown.close();
                return KeyOutcome::Redraw;
            }
            _ => {}
        }
    }

    // 13. COMMS Tab — Focus Cycling, Scrolling, Sidebar Nav & Composer Entry
    match key.code {
        KeyCode::Tab => {
            app.cycle_focus(shift);
            return KeyOutcome::Redraw;
        }
        KeyCode::BackTab => {
            app.cycle_focus(true);
            return KeyOutcome::Redraw;
        }
        KeyCode::PageUp => {
            app.scroll_lines(-8);
            return KeyOutcome::Redraw;
        }
        KeyCode::PageDown => {
            app.scroll_lines(8);
            return KeyOutcome::Redraw;
        }
        KeyCode::End if app.focus != Focus::Input => {
            app.jump_to_bottom();
            return KeyOutcome::Redraw;
        }
        KeyCode::Char('?') if app.focus != Focus::Input => {
            app.help_search.clear();
            app.help_scroll = 0;
            app.active_modal = ActiveModal::Help;
            return KeyOutcome::Redraw;
        }
        KeyCode::Char('n') if app.is_searching && app.focus != Focus::Input => {
            app.next_match();
            return KeyOutcome::Redraw;
        }
        KeyCode::Char('N') if app.is_searching && app.focus != Focus::Input => {
            app.prev_match();
            return KeyOutcome::Redraw;
        }
        // Sidebar keyboard navigation when Sidebar is focused
        KeyCode::Up | KeyCode::Char('k') if app.focus == Focus::Sidebar => {
            app.step_conversation(false);
            return KeyOutcome::Redraw;
        }
        KeyCode::Down | KeyCode::Char('j') if app.focus == Focus::Sidebar => {
            app.step_conversation(true);
            return KeyOutcome::Redraw;
        }
        KeyCode::Enter if app.focus == Focus::Sidebar => {
            app.focus = Focus::Input;
            return KeyOutcome::Redraw;
        }
        KeyCode::Up | KeyCode::Char('k') if app.focus == Focus::Chat => {
            if !app.select_prev_message() {
                app.scroll_lines(-2);
            }
            return KeyOutcome::Redraw;
        }
        KeyCode::Down | KeyCode::Char('j') if app.focus == Focus::Chat => {
            app.scroll_lines(2);
            return KeyOutcome::Redraw;
        }
        // Pressing `↑` on an empty composer enters Message Action Mode on the latest message!
        KeyCode::Up if app.focus == Focus::Input && app.composer.is_empty() => {
            if app.select_prev_message() {
                app.focus = Focus::Chat;
                return KeyOutcome::Redraw;
            }
            if app.composer.handle_key(key) {
                return KeyOutcome::Redraw;
            }
            return KeyOutcome::Noop;
        }
        KeyCode::Esc => {
            if app.editing_msg_id.is_some() {
                app.clear_editing();
                app.composer.clear();
                app.slash_dropdown.open = false;
                return KeyOutcome::Redraw;
            }
            if app.reply_to.is_some() {
                app.clear_reply_to();
                return KeyOutcome::Redraw;
            }
            if app.is_searching {
                app.perform_search(String::new());
                app.focus = Focus::Input;
                return KeyOutcome::Redraw;
            }
            if !app.composer.is_empty() && app.focus == Focus::Input {
                app.composer.clear();
                app.slash_dropdown.open = false;
                return KeyOutcome::Redraw;
            }
            if app.focus != Focus::Input {
                app.focus = Focus::Input;
                return KeyOutcome::Redraw;
            }
            return KeyOutcome::Noop;
        }
        KeyCode::Enter if app.focus == Focus::Input && !shift && !alt => {
            let text = app.composer.value();
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                return KeyOutcome::Noop;
            }
            app.composer.push_history(trimmed.clone());
            app.composer.clear();
            app.slash_dropdown.open = false;

            // If currently editing an existing message, dispatch MessageEdit instead of new message
            if let Some((edit_id, edit_ch)) = app.editing_msg_id.take() {
                if let Some(m) = app.messages.iter_mut().find(|m| m.id == edit_id) {
                    m.content = format!("{trimmed} *(edited)*");
                    m.reveal = crate::ui::smooth_text::MessageReveal::new(
                        &m.content,
                        app.settings.reveal_mode,
                        true,
                    );
                }
                if let Some(ref tx) = net_tx {
                    let _ = tx
                        .send(NetCommand::Send(WireMessage::MessageEdit {
                            message_id: edit_id,
                            channel: edit_ch,
                            sender: app.username.clone(),
                            new_content: trimmed,
                        }))
                        .await;
                }
                app.show_toast(format!("Edited message #{edit_id}"), ToastLevel::Success);
                return KeyOutcome::Redraw;
            }

            if let Some(outcome) = execute_command(
                app,
                &trimmed,
                vault,
                net_tx,
                ev_tx,
                upload_queue,
                download_whitelist,
                pending_offers,
                behavior,
            )
            .await
            {
                return outcome;
            }
            return KeyOutcome::Redraw;
        }
        _ if app.focus == Focus::Input => {
            if app.composer.handle_key(key) {
                let val = app.composer.value();
                app.refresh_composer_dropdown();

                // OPSEC: NEVER transmit Typing indicators when Anonymous Ring Mode is armed or typing `/anon`!
                if !app.anon_mode && !val.starts_with('/') && !val.is_empty() {
                    if last_typing_sent.elapsed() > Duration::from_millis(1200) {
                        if let Some(ref tx) = net_tx {
                            let _ = tx.try_send(NetCommand::Send(WireMessage::Typing {
                                user: app.username.clone(),
                                is_typing: true,
                            }));
                        }
                        *last_typing_sent = Instant::now();
                    }
                }
                return KeyOutcome::Redraw;
            }
            return KeyOutcome::Noop;
        }
        _ => KeyOutcome::Noop,
    }
}

fn rect_contains(rect: Option<ratatui::layout::Rect>, col: u16, row: u16) -> bool {
    rect.is_some_and(|r| {
        r.width > 0
            && r.height > 0
            && col >= r.x
            && col < r.right()
            && row >= r.y
            && row < r.bottom()
    })
}

fn handle_mouse_event(
    app: &mut AppState,
    me: MouseEvent,
    scroll_norm: &mut ScrollNormalizer,
) -> MouseOutcome {
    let col = me.column;
    let row = me.row;
    let now = Instant::now();

    match me.kind {
        MouseEventKind::Moved => {
            app.mouse_pos = Some((col, row));
            if app.slash_dropdown.open {
                app.slash_dropdown.hovered = app.slash_dropdown.hit_test(col, row);
            }
            MouseOutcome::Redraw
        }
        MouseEventKind::ScrollUp => {
            match app.active_modal {
                ActiveModal::Help => app.help_scroll = app.help_scroll.saturating_sub(2),
                ActiveModal::MessageInspect => {
                    app.inspect_scroll = app.inspect_scroll.saturating_sub(2)
                }
                ActiveModal::None
                    if app.current_tab == Tab::Comms
                        && app.slash_dropdown.open
                        && app.slash_dropdown.contains_point(col, row) =>
                {
                    app.slash_dropdown.move_up();
                }
                ActiveModal::None if app.current_tab == Tab::Comms => {
                    let delta = scroll_norm.on_wheel(-1, now);
                    app.scroll_lines(delta.min(-1));
                }
                ActiveModal::None if app.current_tab == Tab::Vault => app.vault_navigate(true),
                _ => return MouseOutcome::Noop,
            }
            MouseOutcome::Redraw
        }
        MouseEventKind::ScrollDown => {
            match app.active_modal {
                ActiveModal::Help => app.help_scroll = app.help_scroll.saturating_add(2),
                ActiveModal::MessageInspect => {
                    app.inspect_scroll = app.inspect_scroll.saturating_add(2)
                }
                ActiveModal::None
                    if app.current_tab == Tab::Comms
                        && app.slash_dropdown.open
                        && app.slash_dropdown.contains_point(col, row) =>
                {
                    app.slash_dropdown.move_down();
                }
                ActiveModal::None if app.current_tab == Tab::Comms => {
                    let delta = scroll_norm.on_wheel(1, now);
                    app.scroll_lines(delta.max(1));
                }
                ActiveModal::None if app.current_tab == Tab::Vault => app.vault_navigate(false),
                _ => return MouseOutcome::Noop,
            }
            MouseOutcome::Redraw
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // 1. Active Modal clicks (`[✗]`, outside to close, or settings row)
            if app.active_modal != ActiveModal::None {
                if app.hit_areas.modal_hits.clicked_close(col, row)
                    || app.hit_areas.modal_hits.clicked_outside(col, row)
                {
                    if app.active_modal == ActiveModal::VaultPreview {
                        app.vault_preview = None;
                    }
                    app.active_modal = ActiveModal::None;
                    return MouseOutcome::Redraw;
                }
                if app.active_modal == ActiveModal::Settings {
                    for (idx, rect) in app.settings_row_rects.clone().iter().enumerate() {
                        if rect.width > 0 && col >= rect.x && col < rect.right() && row == rect.y {
                            app.settings_selected = idx;
                            if let Some(msg) = step_setting(app, idx, true) {
                                app.show_toast(msg, ToastLevel::Info);
                            }
                            return MouseOutcome::Redraw;
                        }
                    }
                }
                if app.active_modal == ActiveModal::PinnedDrawer {
                    for (mid, rect) in app.hit_areas.pinned_row_rects.clone() {
                        if rect.width > 0 && col >= rect.x && col < rect.right() && row == rect.y {
                            app.active_modal = ActiveModal::None;
                            if app.jump_to_message_id(mid) {
                                app.show_toast(
                                    format!("Jumped to pinned message #{mid}"),
                                    ToastLevel::Info,
                                );
                            }
                            return MouseOutcome::Redraw;
                        }
                    }
                }
                return MouseOutcome::Noop;
            }

            // 2. Top Bar Tab & `[Ctrl+K]` Quick Switcher Clicks
            for (tab, rect) in app.hit_areas.tab_rects {
                if rect.width > 0 && col >= rect.x && col < rect.right() && row == rect.y {
                    app.set_tab(tab);
                    return MouseOutcome::Redraw;
                }
            }
            if rect_contains(app.hit_areas.palette_btn, col, row) {
                app.open_command_palette();
                return MouseOutcome::Redraw;
            }

            // 3. Split-Pane Vault Studio Clicks
            if app.current_tab == Tab::Vault {
                if rect_contains(app.hit_areas.vault_sys_toggle_btn, col, row) {
                    app.vault_show_system_files = !app.vault_show_system_files;
                    app.vault_confirm_delete = None;
                    app.vault_state.select(Some(0));
                    app.clear_vault_live_preview();
                    app.show_toast(
                        if app.vault_show_system_files {
                            "Showing internal Vault system files (protected)"
                        } else {
                            "Hiding internal Vault system files"
                        },
                        ToastLevel::Info,
                    );
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.vault_add_btn, col, row) {
                    if app.vault_available && !app.is_demo_mode {
                        app.open_browser(true);
                    } else {
                        app.show_toast(
                            "Vault write unavailable in ephemeral/demo mode",
                            ToastLevel::Warning,
                        );
                    }
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.vault_mode_btn, col, row) {
                    let next_lbl = if let Some(ref mut prev) = app.vault_live_preview {
                        prev.mode = prev.mode.next();
                        prev.scroll = 0;
                        Some(prev.mode.label())
                    } else {
                        None
                    };
                    if let Some(lbl) = next_lbl {
                        app.show_toast(format!("Preview mode: {lbl}"), ToastLevel::Info);
                    }
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.vault_extract_btn, col, row) {
                    if let Some(name) = app.selected_vault_file() {
                        return MouseOutcome::RunCommand(format!("/vault_get {name}"));
                    }
                }
                if rect_contains(app.hit_areas.vault_shred_btn, col, row) {
                    if let Some(name) = app.selected_vault_file() {
                        if isotope_vault::is_protected_vault_entry(&name) {
                            app.vault_confirm_delete = None;
                            app.show_toast(
                                format!(
                                    "Protected ISOTOPE system file '{name}' cannot be shredded"
                                ),
                                ToastLevel::Error,
                            );
                            return MouseOutcome::Redraw;
                        } else if app.vault_confirm_delete.as_deref() == Some(name.as_str()) {
                            app.vault_confirm_delete = None;
                            return MouseOutcome::RunCommand(format!("/vault_del {name}"));
                        } else {
                            app.vault_confirm_delete = Some(name.clone());
                            app.show_toast(
                                format!("Click Shred or press 'd' again to shred '{name}'"),
                                ToastLevel::Warning,
                            );
                            return MouseOutcome::Redraw;
                        }
                    }
                }
                for (vis_idx, rect) in app.hit_areas.vault_row_rects.clone() {
                    if col >= rect.x && col < rect.right() && row == rect.y {
                        app.vault_state.select(Some(vis_idx));
                        app.vault_confirm_delete = None;
                        return MouseOutcome::Redraw;
                    }
                }
                return MouseOutcome::Noop;
            }

            if app.current_tab != Tab::Comms {
                return MouseOutcome::Noop;
            }

            // 4. Unified Slash / User-Arg / `@mention` Dropdown Click
            if app.slash_dropdown.open {
                if let Some(idx) = app.slash_dropdown.hit_test(col, row) {
                    app.slash_dropdown.selected = idx;
                    let current = app.composer.value();
                    if let Some((new_text, _)) = app.slash_dropdown.apply_selected(&current) {
                        app.composer.set_text(&new_text);
                        app.refresh_composer_dropdown();
                        app.focus = Focus::Input;
                    }
                    return MouseOutcome::Redraw;
                }
            }

            // 5. Sidebar Clicks (`#channels`, `[x]` leave button, `[+]` join button, `@DM` peers)
            if rect_contains(app.hit_areas.join_channel_btn, col, row) {
                app.inline_search_open = false;
                app.selected_msg_index = None;
                app.focus = Focus::Input;
                app.composer.set_text("/join ");
                app.slash_dropdown.open = false;
                return MouseOutcome::Redraw;
            }
            for (ch, rect) in app.hit_areas.channel_close_rects.clone() {
                if col >= rect.x && col < rect.right() && row == rect.y {
                    return MouseOutcome::RunCommand(format!("/leave {ch}"));
                }
            }
            for (ch, rect) in app.hit_areas.channel_rects.clone() {
                if col >= rect.x && col < rect.right() && row == rect.y {
                    app.switch_channel(&ch);
                    app.focus = Focus::Input;
                    return MouseOutcome::Redraw;
                }
            }
            for (peer, rect) in app.hit_areas.dm_rects.clone() {
                if col >= rect.x && col < rect.right() && row == rect.y {
                    app.open_dm(&peer);
                    app.focus = Focus::Input;
                    return MouseOutcome::Redraw;
                }
            }

            // 6. Room Header Quick Buttons (`◆ N pinned`, `[⌕ Ctrl+F]`, `[◆ Verify]`, `[Lock]`)
            if rect_contains(app.hit_areas.room_pinned_btn, col, row) {
                app.pinned_drawer_selected = 0;
                app.active_modal = ActiveModal::PinnedDrawer;
                return MouseOutcome::Redraw;
            }
            if rect_contains(app.hit_areas.room_search_btn, col, row) {
                if app.inline_search_open {
                    app.close_inline_search();
                } else {
                    app.open_inline_search();
                }
                return MouseOutcome::Redraw;
            }
            if rect_contains(app.hit_areas.room_verify_btn, col, row) {
                let target_peer = app
                    .active_target
                    .peer_name()
                    .map(|s| s.to_string())
                    .or_else(|| app.peers.first().cloned());
                if let Some(peer) = target_peer {
                    return MouseOutcome::RunCommand(format!("/verify {peer}"));
                } else {
                    app.show_toast("No peers online to verify", ToastLevel::Warning);
                    return MouseOutcome::Redraw;
                }
            }
            if rect_contains(app.hit_areas.room_lock_btn, col, row) {
                app.clear_vault_live_preview();
                app.vault_preview = None;
                return MouseOutcome::LockAndSwitchHub;
            }

            // 7. Inline Search Bar Buttons (`[Scope ▾]`, `[↑ Prev]`, `[↓ Next]`, `[✗ Esc]`)
            if app.inline_search_open {
                if rect_contains(app.hit_areas.search_scope_btn, col, row) {
                    app.inline_search_scope = app.inline_search_scope.next();
                    let q = app.inline_search_query.clone();
                    app.perform_search(q);
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.search_prev_btn, col, row) {
                    app.prev_match();
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.search_next_btn, col, row) {
                    app.next_match();
                    return MouseOutcome::Redraw;
                }
                if rect_contains(app.hit_areas.search_close_btn, col, row) {
                    app.close_inline_search();
                    return MouseOutcome::Redraw;
                }
            }

            // 8. Clickable `SelectionBox` Action Pills (`[a Accept] [y Copy] [r Reply] [e Edit] [x Del] [p Pin] [o Inspect]`)
            if let Some(sel_idx) = app.selected_msg_index {
                let pills = app.hit_areas.selection_pills;
                if rect_contains(pills.accept_pill, col, row) {
                    if let Some(fid) = app.messages.get(sel_idx).and_then(|m| m.file_offer_id) {
                        app.selected_msg_index = None;
                        app.focus = Focus::Input;
                        return MouseOutcome::RunCommand(format!("/get {fid}"));
                    }
                }
                if rect_contains(pills.edit_pill, col, row) {
                    app.start_edit_message(sel_idx);
                    return MouseOutcome::Redraw;
                }
                if rect_contains(pills.delete_pill, col, row) {
                    if let Some(mid) = app.messages.get(sel_idx).map(|m| m.id) {
                        return MouseOutcome::RunCommand(format!("/retract {mid}"));
                    }
                }
                if rect_contains(pills.copy_pill, col, row) {
                    if let Some(m) = app.messages.get(sel_idx) {
                        let _ = crate::ui::terminal::copy_to_clipboard(&m.content);
                        app.show_toast("Copied message to clipboard + OSC 52", ToastLevel::Success);
                    }
                    return MouseOutcome::Redraw;
                }
                if rect_contains(pills.reply_pill, col, row) {
                    app.set_reply_to_message(sel_idx);
                    return MouseOutcome::Redraw;
                }
                if rect_contains(pills.pin_pill, col, row) {
                    if let Some(mid) = app.messages.get(sel_idx).map(|m| m.id) {
                        return MouseOutcome::RunCommand(format!("/pin {mid}"));
                    }
                }
                if rect_contains(pills.inspect_pill, col, row) {
                    app.inspect_scroll = 0;
                    app.active_modal = ActiveModal::MessageInspect;
                    return MouseOutcome::Redraw;
                }
            }

            // 9. Reply/Edit Banner `[Esc clear]` & Composer Mode Chips (`[◈ ANON] [◷ TTL] [+ File] [/ Cmds]`)
            let chips = app.hit_areas.composer_chips;
            if rect_contains(chips.reply_clear_btn, col, row) {
                if app.editing_msg_id.is_some() {
                    app.clear_editing();
                    app.composer.clear();
                } else {
                    app.clear_reply_to();
                }
                return MouseOutcome::Redraw;
            }
            if rect_contains(chips.anon_chip, col, row) {
                app.anon_mode = !app.anon_mode;
                app.show_toast(
                    if app.anon_mode {
                        "Anonymous Ring Mode (Ristretto255 SAG): ON"
                    } else {
                        "Anonymous Ring Mode: OFF"
                    },
                    if app.anon_mode {
                        ToastLevel::Success
                    } else {
                        ToastLevel::Info
                    },
                );
                return MouseOutcome::Redraw;
            }
            if rect_contains(chips.ttl_chip, col, row) {
                app.cycle_composer_ttl();
                app.show_toast(
                    format!("Self-Destruct TTL: {}", app.composer_ttl_label()),
                    ToastLevel::Info,
                );
                return MouseOutcome::Redraw;
            }
            if rect_contains(chips.attach_chip, col, row) {
                app.open_browser(false);
                return MouseOutcome::Redraw;
            }
            if rect_contains(chips.cmds_chip, col, row) {
                app.focus = Focus::Input;
                app.selected_msg_index = None;
                app.composer.set_text("/");
                app.refresh_composer_dropdown();
                return MouseOutcome::Redraw;
            }

            // 10. Scrollbar Click-to-Jump
            if let Some(sb) = app.hit_areas.scrollbar_rect {
                if col >= sb.x.saturating_sub(1)
                    && col <= sb.right()
                    && row >= sb.y
                    && row < sb.bottom()
                {
                    let res = scrollbar_click_to_offset(
                        row - sb.y,
                        sb.height,
                        app.hit_areas.chat_total_lines,
                        app.hit_areas.chat_viewport_lines,
                    );
                    match res {
                        ScrollbarClickResult::Top => {
                            app.scroll_offset = 0;
                            app.follow_tail = false;
                        }
                        ScrollbarClickResult::Bottom => app.jump_to_bottom(),
                        ScrollbarClickResult::Offset(off) => {
                            app.scroll_offset = off;
                            app.follow_tail = false;
                        }
                    }
                    return MouseOutcome::Redraw;
                }
            }

            // 11. Click any quoted reply card -> jump straight to the original message!
            for (parent_id, rect) in app.hit_areas.reply_jump_rects.clone() {
                if col >= rect.x && col < rect.right() && row >= rect.y && row < rect.bottom() {
                    if app.jump_to_message_id(parent_id) {
                        app.show_toast(
                            format!("Jumped to original message #{parent_id}"),
                            ToastLevel::Info,
                        );
                    } else {
                        app.show_toast(
                            "Original message not in current buffer",
                            ToastLevel::Warning,
                        );
                    }
                    return MouseOutcome::Redraw;
                }
            }

            // 12. Click any rendered message -> enter Message Action Mode on that message!
            for (msg_idx, rect) in app.hit_areas.message_rects.clone() {
                if col >= rect.x && col < rect.right() && row >= rect.y && row < rect.bottom() {
                    app.selected_msg_index = Some(msg_idx);
                    app.focus = Focus::Chat;
                    app.follow_tail = false;
                    return MouseOutcome::Redraw;
                }
            }

            // 12. Composer vs Chat Focus Click
            let comp = app.hit_areas.composer_rect;
            if col >= comp.x && col < comp.right() && row >= comp.y && row < comp.bottom() {
                app.selected_msg_index = None;
                app.inline_search_open = false;
                app.focus = Focus::Input;
                return MouseOutcome::Redraw;
            }
            let chat = app.hit_areas.chat_area;
            if col >= chat.x && col < chat.right() && row >= chat.y && row < chat.bottom() {
                app.focus = Focus::Chat;
                return MouseOutcome::Redraw;
            }
            MouseOutcome::Noop
        }
        _ => MouseOutcome::Noop,
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_command(
    app: &mut AppState,
    raw_cmd: &str,
    vault: &mut Option<HiddenVault>,
    net_tx: &Option<mpsc::Sender<NetCommand>>,
    ev_tx: &mpsc::Sender<NetEvent>,
    upload_queue: &mut HashMap<u32, PathBuf>,
    download_whitelist: &mut HashSet<u32>,
    pending_offers: &mut HashMap<u32, (String, String, [u8; 32])>,
    behavior: &mut BehaviorProfile,
) -> Option<KeyOutcome> {
    let cmd = raw_cmd.trim();
    if cmd.starts_with('/') {
        behavior.record_command();
        if app.sent_command_history.last().map(|s| s.as_str()) != Some(cmd) {
            app.sent_command_history.push(cmd.to_string());
            if app.sent_command_history.len() > 200 {
                app.sent_command_history.remove(0);
            }
        }
    } else {
        behavior.record_message();
    }

    if cmd == "/quit" {
        return Some(KeyOutcome::Quit);
    }
    if cmd == "/nuke" {
        return Some(KeyOutcome::Panic);
    }
    if cmd == "/settings" {
        app.active_modal = ActiveModal::Settings;
        return None;
    }
    if cmd == "/help" {
        app.help_search.clear();
        app.help_scroll = 0;
        app.active_modal = ActiveModal::Help;
        return None;
    }
    if cmd == "/clear" {
        app.messages.clear();
        app.scroll_offset = 0;
        app.follow_tail = true;
        app.show_toast("Cleared local chat buffer", ToastLevel::Info);
        return None;
    }
    if cmd == "/browse" {
        app.open_browser(false);
        return None;
    }
    if cmd == "/rekey" {
        if app.is_demo_mode {
            app.dashboard_state.rekey_epoch += 1;
            app.dashboard_state.msgs_until_rekey = isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD;
            app.show_toast(
                format!(
                    "Demo rotated Kyber-1024 · Epoch #{}",
                    app.dashboard_state.rekey_epoch
                ),
                ToastLevel::Success,
            );
            return None;
        }
        if let Some(ref tx) = net_tx {
            let _ = tx.send(NetCommand::ForceRekey).await;
            app.show_toast("Initiated Kyber-1024 key rotation...", ToastLevel::Info);
        } else {
            app.show_toast("Not connected to hub", ToastLevel::Warning);
        }
        return None;
    }
    if cmd == "/debug fps" || cmd == "/fps" {
        let next = !(app.show_fps_hud || app.settings.show_fps_hud);
        app.show_fps_hud = next;
        app.settings.show_fps_hud = next;
        app.show_toast(
            format!("Render HUD: {}", if next { "ON" } else { "OFF" }),
            ToastLevel::Info,
        );
        return None;
    }
    if let Some(ch_raw) = cmd.strip_prefix("/join ") {
        let ch = ch_raw.trim().trim_start_matches('#').to_string();
        if !ch.is_empty() {
            app.switch_channel(&ch);
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::ChannelSubscribe {
                        channel: ch.clone(),
                    }))
                    .await;
            }
            app.show_toast(format!("Joined channel #{ch}"), ToastLevel::Success);
        }
        return None;
    }
    if cmd == "/leave" || cmd.starts_with("/leave ") {
        let ch_req = cmd
            .strip_prefix("/leave")
            .unwrap_or("")
            .trim()
            .trim_start_matches('#')
            .to_string();
        let target_ch = if ch_req.is_empty() {
            app.active_target
                .channel_name()
                .map(|s| s.to_string())
                .unwrap_or_default()
        } else {
            ch_req
        };
        if let Some(left) = app.leave_channel(&target_ch) {
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::ChannelUnsubscribe {
                        channel: left.clone(),
                    }))
                    .await;
            }
            app.show_toast(format!("Left channel #{left}"), ToastLevel::Info);
        } else {
            app.show_toast(
                "Cannot leave primary channel (use /join <name> to open another)",
                ToastLevel::Warning,
            );
        }
        return None;
    }
    if cmd == "/pins" {
        app.pinned_drawer_selected = 0;
        app.active_modal = ActiveModal::PinnedDrawer;
        return None;
    }
    if let Some(id_raw) = cmd.strip_prefix("/retract ") {
        if let Ok(mid) = id_raw.trim().parse::<u64>() {
            let retract_info = app.messages.iter().find(|m| m.id == mid).and_then(|m| {
                let is_own = (m.sender == app.username || m.sender.starts_with("You -> "))
                    && m.kind != MessageKind::System
                    && m.kind != MessageKind::AnonRing;
                if is_own {
                    let ch_key = match &m.target {
                        ConversationTarget::Channel(ch) => ch.clone(),
                        ConversationTarget::Direct(peer) => format!("@{peer}"),
                    };
                    Some(ch_key)
                } else {
                    None
                }
            });
            if let Some(ch_key) = retract_info {
                app.messages.retain(|m| m.id != mid);
                app.pinned_ids.remove(&mid);
                app.selected_msg_index = None;
                if let Some(ref tx) = net_tx {
                    let _ = tx
                        .send(NetCommand::Send(WireMessage::MessageRetract {
                            message_id: mid,
                            channel: ch_key,
                            sender: app.username.clone(),
                        }))
                        .await;
                }
                app.show_toast(format!("Retracted message #{mid}"), ToastLevel::Info);
            } else {
                app.show_toast(
                    "You can only retract your own messages",
                    ToastLevel::Warning,
                );
            }
        }
        return None;
    }
    if let Some(body) = cmd.strip_prefix("/anon ") {
        let body = body.trim();
        if !body.is_empty() {
            // Construct a real Ristretto255 SAG ring signature over a decoy + self anonymity ring
            let my_seed: [u8; 32] = rand::random();
            let my_pk = isotope_crypto::derive_ring_public_key(&my_seed);
            let mut ring_vecs = vec![my_pk];
            for _ in 0..app.peers.len().max(2) {
                ring_vecs.push(RingKeypair::generate().public.to_vec());
            }
            let sig = ring_sign(body.as_bytes(), &my_seed, &ring_vecs);
            {
                if app.is_demo_mode {
                    let lid = app.next_local_id;
                    app.next_local_id += 1;
                    app.add_msg_with_id(
                        lid,
                        format!("Anonymous (1/{})", ring_vecs.len()),
                        body.to_string(),
                        MessageKind::AnonRing,
                        None,
                    );
                } else if let Some(ref tx) = net_tx {
                    let ring_keys: Vec<[u8; 32]> = ring_vecs
                        .iter()
                        .filter_map(|v| v.as_slice().try_into().ok())
                        .collect();
                    let _ = tx
                        .send(NetCommand::Send(WireMessage::AnonRingMessage {
                            id: 0,
                            channel: app.group.clone(),
                            payload: body.as_bytes().to_vec(),
                            ring_keys,
                            signature: sig,
                            timestamp: Utc::now(),
                        }))
                        .await;
                }
                app.show_toast(
                    "Dispatched Ristretto255 ring-signed anonymous frame",
                    ToastLevel::Success,
                );
            }
        }
        return None;
    }
    if let Some(peer_raw) = cmd.strip_prefix("/verify ") {
        let peer = peer_raw.trim().trim_start_matches('@').to_string();
        if !peer.is_empty() {
            let local_bytes = blake3::hash(app.identity_fp.as_bytes());
            let peer_bytes = blake3::hash(peer.as_bytes());
            let sn = SafetyNumber::compute(local_bytes.as_bytes(), peer_bytes.as_bytes());
            app.safety_verify = Some(SafetyVerifyModalState {
                peer_handle: peer.clone(),
                peer_fp: hex::encode(&peer_bytes.as_bytes()[..16]),
                safety: sn,
                trust_state: TrustState::TofuPinned,
            });
            app.active_modal = ActiveModal::SafetyVerify;
        }
        return None;
    }
    if cmd == "/backup-shards" {
        let seed = blake3::hash(app.identity_fp.as_bytes());
        if let Ok(shards) = split_secret(seed.as_bytes(), 3, 5) {
            let formatted = shards
                .iter()
                .map(RecoveryShard::encode)
                .collect::<Vec<_>>()
                .join("\n");
            let lid = app.next_local_id;
            app.next_local_id += 1;
            app.add_msg_with_id(
                lid,
                "Shamir Vault".into(),
                format!("**GF(256) 3-of-5 Recovery Shards** (store offline in separate locations):\n```text\n{formatted}\n```"),
                MessageKind::System,
                Some(120),
            );
            app.show_toast(
                "Generated 3-of-5 recovery shards (auto-burns in 120s)",
                ToastLevel::Warning,
            );
        }
        return None;
    }
    if let Some(fname_raw) = cmd.strip_prefix("/preview ") {
        let fname = fname_raw.trim().to_string();
        if !fname.is_empty() {
            if let Some(v) = vault.as_mut() {
                match v.read_file(&fname) {
                    Ok(bytes) => {
                        app.vault_preview = Some(VaultPreviewState::new(fname, bytes));
                        app.active_modal = ActiveModal::VaultPreview;
                    }
                    Err(e) => {
                        app.show_toast(format!("Vault preview failed: {e}"), ToastLevel::Error)
                    }
                }
            } else if app.is_demo_mode {
                let sample = format!(
                    "# Demo Encrypted Vault File: {fname}\n\n- **Volume**: Dual-Region HiddenVault\n- **Zero-Disk RAM Preview**: Active\n\n```rust\nprintln!(\"Decrypted strictly in zeroized RAM!\");\n```"
                );
                app.vault_preview = Some(VaultPreviewState::new(fname, sample.into_bytes()));
                app.active_modal = ActiveModal::VaultPreview;
            } else {
                app.show_toast("Vault is locked or Ghost mode active", ToastLevel::Warning);
            }
        }
        return None;
    }
    if let Some(id_raw) = cmd.strip_prefix("/pin ") {
        if let Ok(mid) = id_raw.trim().parse::<u64>() {
            let pinned = if app.pinned_ids.contains(&mid) {
                app.pinned_ids.remove(&mid);
                false
            } else {
                app.pinned_ids.insert(mid);
                true
            };
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::MessagePin {
                        message_id: mid,
                        channel: app.group.clone(),
                        pinned_by: app.username.clone(),
                        pinned,
                    }))
                    .await;
            }
            app.show_toast(
                if pinned {
                    format!("Pinned #{mid}")
                } else {
                    format!("Unpinned #{mid}")
                },
                ToastLevel::Info,
            );
        }
        return None;
    }
    if let Some(name) = cmd.strip_prefix("/theme ") {
        if let Some(kind) = ThemeKind::from_name(name) {
            app.settings.theme_kind = kind;
            app.theme = kind.resolve();
            app.show_toast(
                format!("Theme: {}", kind.display_name()),
                ToastLevel::Success,
            );
        } else {
            app.show_toast(
                "Themes: night | oscura | tokyonight | rosepine | day | terminal",
                ToastLevel::Warning,
            );
        }
        return None;
    }
    if cmd == "/theme" {
        app.active_modal = ActiveModal::Settings;
        app.settings_selected = 0;
        return None;
    }
    if let Some(query) = cmd.strip_prefix("/search ") {
        app.open_inline_search();
        app.perform_search(query.to_string());
        return None;
    }
    if cmd == "/search" {
        app.open_inline_search();
        return None;
    }
    if let Some(rest) = cmd.strip_prefix("/react ") {
        let parts: Vec<&str> = rest.splitn(2, ' ').collect();
        if parts.len() == 2 {
            if let Ok(msg_id) = parts[0].trim().parse::<u64>() {
                let emoji = parts[1].trim().to_string();
                if !emoji.is_empty() {
                    if app.is_demo_mode {
                        app.add_reaction(msg_id, emoji, app.username.clone());
                    } else if let Some(ref tx) = net_tx {
                        let _ = tx
                            .send(NetCommand::Send(WireMessage::Reaction {
                                message_id: msg_id,
                                emoji,
                                sender: app.username.clone(),
                            }))
                            .await;
                    }
                    return None;
                }
            }
        }
        app.show_toast("Usage: /react <msg_id> <emoji>", ToastLevel::Warning);
        return None;
    }
    if let Some(rest) = cmd.strip_prefix("/msg ") {
        let parts: Vec<&str> = rest.splitn(2, ' ').collect();
        if parts.len() == 2 {
            let target = parts[0].trim().trim_start_matches('@');
            let content = parts[1].trim();
            let local_id = app.next_local_id;
            app.next_local_id += 1;
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::DirectMessage {
                        id: local_id,
                        sender: app.username.clone(),
                        target: target.to_string(),
                        content: content.to_string(),
                        timestamp: Utc::now(),
                        ttl: None,
                    }))
                    .await;
            }
            app.add_msg_in_room(
                local_id,
                app.username.clone(),
                content.to_string(),
                MessageKind::DirectMessage,
                None,
                ConversationTarget::Direct(target.to_string()),
                None,
            );
            app.open_dm(target);
        } else {
            app.show_toast("Usage: /msg <user> <message>", ToastLevel::Warning);
        }
        return None;
    }
    if let Some(rest) = cmd.strip_prefix("/ttl ") {
        let parts: Vec<&str> = rest.splitn(3, ' ').collect();
        if parts.len() == 3 {
            let target = parts[0].trim().trim_start_matches('@');
            let seconds = parts[1].trim().parse::<u64>().unwrap_or(30);
            let content = parts[2].trim();
            let local_id = app.next_local_id;
            app.next_local_id += 1;
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::DirectMessage {
                        id: local_id,
                        sender: app.username.clone(),
                        target: target.to_string(),
                        content: content.to_string(),
                        timestamp: Utc::now(),
                        ttl: Some(seconds),
                    }))
                    .await;
            }
            app.add_msg_in_room(
                local_id,
                app.username.clone(),
                content.to_string(),
                MessageKind::DirectMessage,
                Some(seconds),
                ConversationTarget::Direct(target.to_string()),
                None,
            );
            app.open_dm(target);
        } else {
            app.show_toast(
                "Usage: /ttl <user> <seconds> <message>",
                ToastLevel::Warning,
            );
        }
        return None;
    }
    if let Some(path_part) = cmd.strip_prefix("/send") {
        let path_part = path_part.trim();
        if path_part.is_empty() {
            app.open_browser(false);
            return None;
        }
        let path = expand_path(path_part);
        if let Ok(metadata) = fs::metadata(&path) {
            if path.is_file() {
                let size = metadata.len();
                if size > MAX_FILE_SIZE {
                    app.show_toast(
                        format!("File too large ({} MB > 10 MB)", size / 1024 / 1024),
                        ToastLevel::Error,
                    );
                } else if let Ok(raw) = fs::read(&path) {
                    let blake3_hash = *blake3::hash(&raw).as_bytes();
                    let id = rand::thread_rng().gen_range(1000..9999);
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown_file")
                        .to_string();
                    upload_queue.insert(id, path);
                    app.add_msg(
                        "SYSTEM".into(),
                        format!("Offered **{}** ({} B, ID `{}`)", name, size, id),
                    );
                    if let Some(ref tx) = net_tx {
                        let _ = tx
                            .send(NetCommand::Send(WireMessage::FileOffer {
                                sender: app.username.clone(),
                                file_name: name,
                                file_size: size,
                                id,
                                blake3_hash,
                            }))
                            .await;
                    }
                }
            } else {
                app.show_toast("Path is not a regular file", ToastLevel::Error);
            }
        } else {
            app.show_toast(format!("File not found: {}", path_part), ToastLevel::Error);
        }
        return None;
    }
    if let Some(id_str) = cmd.strip_prefix("/get ") {
        if let Ok(id) = id_str.trim().parse::<u32>() {
            if let Some((name, sender_name, _)) = pending_offers.get(&id).cloned() {
                download_whitelist.insert(id);
                app.add_msg(
                    "SYSTEM".into(),
                    format!("Requesting **{}** (ID `{}`) from {}", name, id, sender_name),
                );
                if let Some(ref tx) = net_tx {
                    let _ = tx
                        .send(NetCommand::Send(WireMessage::FileRequest {
                            receiver: sender_name,
                            file_id: id,
                        }))
                        .await;
                }
            } else {
                app.show_toast(format!("Unknown file ID: {}", id), ToastLevel::Warning);
            }
        }
        return None;
    }
    if let Some(path_str) = cmd.strip_prefix("/vault_put ") {
        let path = expand_path(path_str.trim());
        if path.exists() && path.is_file() {
            if let Some(v) = vault.as_mut() {
                match fs::read(&path) {
                    Ok(data) => {
                        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                        match v.write_file(filename, &data) {
                            Ok(_) => {
                                app.vault_files = v.list_files_with_sizes();
                                app.add_log(format!(
                                    "Stored '{}' ({} B) in Vault",
                                    filename,
                                    data.len()
                                ));
                                app.show_toast(
                                    format!("Encrypted '{}' into Vault", filename),
                                    ToastLevel::Success,
                                );
                            }
                            Err(e) => app
                                .show_toast(format!("Vault write error: {}", e), ToastLevel::Error),
                        }
                    }
                    Err(e) => app.show_toast(format!("Read error: {}", e), ToastLevel::Error),
                }
            } else {
                app.show_toast(
                    "Vault not unlocked (disabled in --temp/demo)",
                    ToastLevel::Warning,
                );
            }
        } else {
            app.show_toast("File not found", ToastLevel::Error);
        }
        return None;
    }
    if let Some(filename) = cmd.strip_prefix("/vault_get ") {
        let raw_name = filename.trim();
        let Some(safe_name) = sanitize_filename(raw_name) else {
            app.show_toast("Invalid filename", ToastLevel::Error);
            return None;
        };
        if let Some(v) = vault.as_mut() {
            match v.read_file(&safe_name) {
                Ok(data) => {
                    if let Err(e) = fs::create_dir_all("downloads") {
                        app.show_toast(format!("mkdir error: {}", e), ToastLevel::Error);
                        return None;
                    }
                    let out_path = Path::new("downloads").join(&safe_name);
                    match fs::write(&out_path, data) {
                        Ok(_) => {
                            app.show_toast(
                                format!("Extracted to downloads/{}", safe_name),
                                ToastLevel::Success,
                            );
                            app.add_log(format!("Extracted vault file to {:?}", out_path));
                        }
                        Err(e) => app.show_toast(format!("Write error: {}", e), ToastLevel::Error),
                    }
                }
                Err(e) => app.show_toast(format!("Vault read error: {}", e), ToastLevel::Error),
            }
        } else if app.is_demo_mode {
            app.show_toast(
                format!("[Demo] Simulated extract of {}", safe_name),
                ToastLevel::Info,
            );
        } else {
            app.show_toast("Vault not available", ToastLevel::Warning);
        }
        return None;
    }
    if let Some(filename) = cmd.strip_prefix("/vault_del ") {
        let raw_name = filename.trim();
        if isotope_vault::is_protected_vault_entry(raw_name) {
            app.show_toast(
                format!(
                    "Protected ISOTOPE system file '{}' cannot be shredded",
                    raw_name
                ),
                ToastLevel::Error,
            );
            return None;
        }
        if let Some(v) = vault.as_mut() {
            match v.delete_file(raw_name) {
                Ok(_) => {
                    app.vault_files = v.list_files_with_sizes();
                    app.show_toast(
                        format!("Shredded '{}' from Vault", raw_name),
                        ToastLevel::Success,
                    );
                    app.add_log(format!("Shredded vault file '{}'", raw_name));
                }
                Err(e) => app.show_toast(format!("Vault delete error: {}", e), ToastLevel::Error),
            }
        } else if app.is_demo_mode {
            app.vault_files.retain(|(n, _)| n != raw_name);
            app.show_toast(format!("[Demo] Removed '{}'", raw_name), ToastLevel::Info);
        } else {
            app.show_toast("Vault not available", ToastLevel::Warning);
        }
        return None;
    }
    if cmd == "/vault_list" {
        if let Some(v) = vault.as_ref() {
            app.vault_files = v.list_files_with_sizes();
            let names: Vec<String> = app.vault_files.iter().map(|(n, _)| n.clone()).collect();
            app.add_msg("SYSTEM".into(), format!("Vault contents: `{:?}`", names));
        } else {
            app.show_toast("Vault not available", ToastLevel::Warning);
        }
        return None;
    }
    if let Some(target) = cmd.strip_prefix("/kick ") {
        let target = target.trim().trim_start_matches('@');
        if !target.is_empty() {
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::AdminCommand {
                        command: "kick".into(),
                        target: target.into(),
                    }))
                    .await;
            }
        }
        return None;
    }
    if let Some(target) = cmd.strip_prefix("/ban ") {
        let target = target.trim().trim_start_matches('@');
        if !target.is_empty() {
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::AdminCommand {
                        command: "ban".into(),
                        target: target.into(),
                    }))
                    .await;
            }
        }
        return None;
    }
    if cmd == "/voice_sim" {
        app.add_log("Encoding simulated voice packet...".into());
        let pcm = simulate_audio_capture();
        if let Ok(encoded) = encode_voice_frame(&pcm) {
            let len = encoded.len();
            if let Some(ref tx) = net_tx {
                let _ = tx
                    .send(NetCommand::Send(WireMessage::VoicePacket { data: encoded }))
                    .await;
            }
            app.show_toast(format!("Sent voice frame ({} B)", len), ToastLevel::Info);
        }
        return None;
    }

    // Standard outgoing message — honors Composer Mode Chips (`anon_mode`, `composer_ttl`),
    // active quoted Reply Banner (`reply_to`), and automatic `@DM` room routing!
    let active_reply = app.reply_to.take();
    app.reply_to_id = None;
    let active_ttl = app.composer_ttl;
    let active_target = app.active_target.clone();

    if app.anon_mode {
        let wire_body = encode_reply_wire_content(active_reply.as_ref(), cmd);
        let my_seed: [u8; 32] = rand::random();
        let my_pk = isotope_crypto::derive_ring_public_key(&my_seed);
        let mut ring_vecs = vec![my_pk];
        for _ in 0..app.peers.len().max(2) {
            ring_vecs.push(RingKeypair::generate().public.to_vec());
        }
        let sig = ring_sign(wire_body.as_bytes(), &my_seed, &ring_vecs);
        if app.is_demo_mode {
            let lid = app.next_local_id;
            app.next_local_id += 1;
            app.add_msg_in_room(
                lid,
                format!("Anonymous (1/{})", ring_vecs.len()),
                cmd.to_string(),
                MessageKind::AnonRing,
                active_ttl,
                active_target,
                active_reply,
            );
        } else if let Some(ref tx) = net_tx {
            let ring_keys: Vec<[u8; 32]> = ring_vecs
                .iter()
                .filter_map(|v| v.as_slice().try_into().ok())
                .collect();
            let _ = tx
                .send(NetCommand::Send(WireMessage::AnonRingMessage {
                    id: 0,
                    channel: app.group.clone(),
                    payload: wire_body.as_bytes().to_vec(),
                    ring_keys,
                    signature: sig,
                    timestamp: Utc::now(),
                }))
                .await;
        } else {
            app.show_toast(
                "Not connected yet — anonymous frame not sent",
                ToastLevel::Warning,
            );
        }
        app.show_toast(
            "Dispatched Ristretto255 ring-signed anonymous frame",
            ToastLevel::Success,
        );
        return None;
    }

    if let ConversationTarget::Direct(peer) = active_target.clone() {
        let wire_body = encode_reply_wire_content(active_reply.as_ref(), cmd);
        let local_id = app.next_local_id;
        app.next_local_id += 1;
        if let Some(ref tx) = net_tx {
            let _ = tx
                .send(NetCommand::Send(WireMessage::DirectMessage {
                    id: local_id,
                    sender: app.username.clone(),
                    target: peer.clone(),
                    content: wire_body,
                    timestamp: Utc::now(),
                    ttl: active_ttl,
                }))
                .await;
        }
        app.add_msg_in_room(
            local_id,
            app.username.clone(),
            cmd.to_string(),
            MessageKind::DirectMessage,
            active_ttl,
            ConversationTarget::Direct(peer.clone()),
            active_reply,
        );
        if app.is_demo_mode {
            app.mark_read(local_id, peer.clone());
            let reply_tx = ev_tx.clone();
            let echo_preview: String = cmd.chars().take(60).collect();
            let reply_id = rand::thread_rng().gen_range(100..999);
            let peer_clone = peer.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(600)).await;
                let _ = reply_tx
                    .send(NetEvent::Message(WireMessage::DirectMessage {
                        id: reply_id,
                        sender: peer_clone,
                        target: "You".into(),
                        content: format!("E2EE DM ack: *\"{}\"*", echo_preview),
                        timestamp: Utc::now(),
                        ttl: active_ttl,
                    }))
                    .await;
            });
        }
        return None;
    }

    // Channel message (explicitly scoped to active channel + supports channel Self-Destruct TTL!)
    let active_channel_name = active_target
        .channel_name()
        .map(|s| s.to_string())
        .unwrap_or_else(|| app.group.clone());
    if app.is_demo_mode {
        let id = app.next_local_id;
        app.next_local_id += 1;
        app.add_msg_in_room(
            id,
            app.username.clone(),
            cmd.to_string(),
            MessageKind::Normal,
            active_ttl,
            active_target,
            active_reply,
        );
        app.mark_read(id, "Cipher".into());
        let reply_tx = ev_tx.clone();
        let echo_preview: String = cmd.chars().take(60).collect();
        let reply_id = rand::thread_rng().gen_range(100..999);
        let reply_ch = active_channel_name.clone();
        tokio::spawn(async move {
            let _ = reply_tx
                .send(NetEvent::Message(WireMessage::Typing {
                    user: "Cipher".into(),
                    is_typing: true,
                }))
                .await;
            tokio::time::sleep(Duration::from_millis(700)).await;
            let _ = reply_tx
                .send(NetEvent::Message(WireMessage::Typing {
                    user: "Cipher".into(),
                    is_typing: false,
                }))
                .await;
            let _ = reply_tx
                .send(NetEvent::Message(WireMessage::Chat {
                    id: reply_id,
                    channel: reply_ch,
                    sender: "Cipher".into(),
                    content: format!(
                        "Copy that — received encrypted payload: *\"{}\"*",
                        echo_preview
                    ),
                    timestamp: Utc::now(),
                    ttl: active_ttl,
                }))
                .await;
        });
    } else if let Some(ref tx) = net_tx {
        let wire_body = encode_reply_wire_content(active_reply.as_ref(), cmd);
        let _ = tx
            .send(NetCommand::Send(WireMessage::Chat {
                id: 0,
                channel: active_channel_name,
                sender: app.username.clone(),
                content: wire_body,
                timestamp: Utc::now(),
                ttl: active_ttl,
            }))
            .await;
    } else {
        app.show_toast("Not connected yet — message not sent", ToastLevel::Warning);
    }

    None
}

/// Handle an inbound `WireMessage`. Returns `true` if the client was kicked and must exit.
#[allow(clippy::too_many_arguments)]
async fn handle_wire_message(
    app: &mut AppState,
    msg: WireMessage,
    net_tx: &Option<mpsc::Sender<NetCommand>>,
    ev_tx: &mpsc::Sender<NetEvent>,
    upload_queue: &mut HashMap<u32, PathBuf>,
    download_whitelist: &mut HashSet<u32>,
    pending_offers: &mut HashMap<u32, (String, String, [u8; 32])>,
    active_downloads: &mut HashMap<u32, ActiveDownload>,
) -> bool {
    match msg {
        WireMessage::Join {
            username, group, ..
        } => {
            app.add_log(format!("{} joined #{}", username, group));
        }
        WireMessage::PeerList { mut peers } => {
            peers.sort_by(|a, b| {
                a.to_lowercase()
                    .cmp(&b.to_lowercase())
                    .then_with(|| a.cmp(b))
            });
            app.peers = peers;
        }
        WireMessage::ChannelMembers { channel, members } => {
            app.channel_members.insert(channel, members);
        }
        WireMessage::DirectMessageAck {
            local_id,
            message_id,
        } => {
            if let Some(m) = app.messages.iter_mut().find(|m| m.id == local_id) {
                m.id = message_id;
            }
        }
        WireMessage::Chat {
            id,
            channel,
            sender,
            content,
            ttl,
            ..
        } => {
            let (reply_to, body) = decode_reply_wire_content(&content);
            let target_ch = if channel.trim().is_empty() {
                app.group.clone()
            } else {
                channel.trim().trim_start_matches('#').to_string()
            };
            let target = ConversationTarget::Channel(target_ch.clone());
            let mentioned = sender != app.username
                && crate::ui::widgets::chat::content_mentions_user(&body, &app.username);
            app.add_msg_in_room(
                id,
                sender.clone(),
                body,
                MessageKind::Normal,
                ttl,
                target,
                reply_to,
            );
            if mentioned {
                app.show_toast(
                    format!("@{sender} mentioned you in #{target_ch}"),
                    ToastLevel::Warning,
                );
            }
            if sender != app.username {
                if let Some(ref tx) = net_tx {
                    let _ = tx.try_send(NetCommand::Send(WireMessage::ReadReceipt {
                        message_id: id,
                        reader: app.username.clone(),
                    }));
                }
            }
        }
        WireMessage::AnonRingMessage {
            id,
            channel,
            payload,
            ring_keys,
            signature,
            ..
        } => {
            let ring_vecs: Vec<Vec<u8>> = ring_keys.iter().map(|k| k.to_vec()).collect();
            if isotope_crypto::ring_verify(&payload, &signature, &ring_vecs) {
                let raw = String::from_utf8_lossy(&payload).to_string();
                let (reply_to, body) = decode_reply_wire_content(&raw);
                app.add_msg_in_room(
                    id,
                    format!("Anonymous (1/{} · #{})", ring_keys.len(), channel),
                    body,
                    MessageKind::AnonRing,
                    None,
                    ConversationTarget::Channel(channel),
                    reply_to,
                );
            }
        }
        WireMessage::MessagePin {
            message_id,
            pinned_by,
            pinned,
            ..
        } => {
            if pinned {
                app.pinned_ids.insert(message_id);
                app.show_toast(
                    format!("{pinned_by} pinned #{message_id}"),
                    ToastLevel::Info,
                );
            } else {
                app.pinned_ids.remove(&message_id);
            }
        }
        WireMessage::MessageEdit {
            message_id,
            new_content,
            ..
        } => {
            if let Some(m) = app.messages.iter_mut().find(|m| m.id == message_id) {
                m.content = format!("{new_content} *(edited)*");
                m.reveal = crate::ui::smooth_text::MessageReveal::new(
                    &m.content,
                    app.settings.reveal_mode,
                    true,
                );
            }
        }
        WireMessage::MessageRetract { message_id, .. } => {
            app.messages.retain(|m| m.id != message_id);
            app.pinned_ids.remove(&message_id);
        }
        WireMessage::System { content } => {
            app.add_log(format!("HUB: {}", content));
            app.add_msg("SYSTEM".into(), content);
        }
        WireMessage::DuressAlert { sender, group } => {
            let alert = format!(
                "EMERGENCY DURESS SIGNAL received from **{}** in #{}! Assume peer device may be compromised.",
                sender, group
            );
            app.add_log(format!("[!] DURESS from {} (#{})", sender, group));
            let local_id = app.next_local_id;
            app.next_local_id += 1;
            app.add_msg_with_id(local_id, sender, alert, MessageKind::DuressAlert, None);
            app.show_toast("EMERGENCY DURESS ALERT RECEIVED!", ToastLevel::Error);
        }
        WireMessage::DirectMessage {
            id,
            sender,
            content,
            ttl,
            ..
        } => {
            let (reply_to, body) = decode_reply_wire_content(&content);
            let target = ConversationTarget::Direct(sender.clone());
            app.add_msg_in_room(
                id,
                sender.clone(),
                body,
                MessageKind::DirectMessage,
                ttl,
                target,
                reply_to,
            );
            if sender != app.username {
                if let Some(ref tx) = net_tx {
                    let _ = tx.try_send(NetCommand::Send(WireMessage::ReadReceipt {
                        message_id: id,
                        reader: app.username.clone(),
                    }));
                }
            }
        }
        WireMessage::Reaction {
            message_id,
            emoji,
            sender,
        } => {
            app.add_reaction(message_id, emoji, sender);
        }
        WireMessage::ReadReceipt { message_id, reader } => {
            app.mark_read(message_id, reader);
        }
        WireMessage::Typing { user, is_typing } => {
            if user != app.username {
                app.set_typing(user, is_typing);
            }
        }
        WireMessage::AdminCommand { command, target } => {
            if target == app.username && command == "kick" {
                return true;
            }
            app.add_log(format!("ADMIN: {} on {}", command, target));
        }
        WireMessage::VoicePacket { data } => {
            if let Ok(len) = decode_voice_frame(&data) {
                app.add_log(format!("Voice packet decoded ({} samples)", len));
            }
        }
        WireMessage::FileOffer {
            sender,
            file_name,
            file_size,
            id,
            blake3_hash,
        } => {
            if file_size > MAX_FILE_SIZE {
                app.add_msg(
                    "SYSTEM".into(),
                    format!("Ignored oversized file offer ({} B > 10 MB)", file_size),
                );
            } else if sender != app.username {
                if let Some(safe_name) = sanitize_filename(&file_name) {
                    pending_offers.insert(id, (safe_name.clone(), sender.clone(), blake3_hash));
                    app.add_msg(
                        "SYSTEM".into(),
                        format!(
                            "**{}** offered `{}` ({} B). Select & press `a` (or run `/get {}`) to accept.",
                            sender, safe_name, file_size, id
                        ),
                    );
                    if let Some(last) = app.messages.last_mut() {
                        last.file_offer_id = Some(id);
                    }
                }
            }
        }
        WireMessage::FileRequest { file_id, receiver } => {
            if let Some(path) = upload_queue.get(&file_id).cloned() {
                let file_name_display = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                app.add_msg(
                    "SYSTEM".into(),
                    format!("Uploading **{}** to {}...", file_name_display, receiver),
                );
                if let Some(tx_net_task) = net_tx.clone() {
                    let tx_ev = ev_tx.clone();
                    tokio::spawn(async move {
                        if let Ok(buffer) = tokio::fs::read(&path).await {
                            let chunk_size = 1024usize;
                            if buffer.is_empty() {
                                let _ = tx_net_task
                                    .send(NetCommand::Send(WireMessage::FileChunk {
                                        file_id,
                                        chunk_index: 0,
                                        total_chunks: 1,
                                        data: vec![],
                                    }))
                                    .await;
                            } else {
                                let total = buffer.len().div_ceil(chunk_size) as u32;
                                for (i, chunk) in buffer.chunks(chunk_size).enumerate() {
                                    if tx_net_task
                                        .send(NetCommand::Send(WireMessage::FileChunk {
                                            file_id,
                                            chunk_index: i as u32,
                                            total_chunks: total,
                                            data: chunk.to_vec(),
                                        }))
                                        .await
                                        .is_err()
                                    {
                                        return;
                                    }
                                    if i % 8 == 0 || i as u32 + 1 == total {
                                        let pct = (i + 1) as f64 / total as f64;
                                        let _ = tx_ev
                                            .send(NetEvent::Progress(
                                                file_name_display.clone(),
                                                pct,
                                            ))
                                            .await;
                                    }
                                    tokio::time::sleep(Duration::from_millis(2)).await;
                                }
                            }
                            let _ = tx_ev
                                .send(NetEvent::TransferComplete(file_name_display))
                                .await;
                        }
                    });
                }
            }
        }
        WireMessage::FileChunk {
            file_id,
            chunk_index,
            total_chunks,
            data,
        } => {
            if download_whitelist.contains(&file_id) && total_chunks > 0 {
                let entry = active_downloads.entry(file_id).or_insert_with(|| {
                    let (name, _, hash) =
                        pending_offers.get(&file_id).cloned().unwrap_or_else(|| {
                            (format!("file_{}.bin", file_id), String::new(), [0u8; 32])
                        });
                    ActiveDownload {
                        name,
                        expected_hash: hash,
                        total_chunks,
                        chunks: HashMap::new(),
                    }
                });

                entry.chunks.insert(chunk_index, data);
                let pct = entry.chunks.len() as f64 / entry.total_chunks as f64;
                app.file_progress = Some((entry.name.clone(), pct));

                if entry.chunks.len() as u32 >= entry.total_chunks {
                    if let Some(done) = active_downloads.remove(&file_id) {
                        download_whitelist.remove(&file_id);
                        app.file_progress = None;

                        let mut assembled = Vec::new();
                        let mut complete = true;
                        for idx in 0..done.total_chunks {
                            if let Some(part) = done.chunks.get(&idx) {
                                assembled.extend_from_slice(part);
                            } else {
                                complete = false;
                                break;
                            }
                        }

                        if !complete {
                            app.show_toast(
                                "Download incomplete — missing chunks",
                                ToastLevel::Error,
                            );
                        } else {
                            let actual_hash = *blake3::hash(&assembled).as_bytes();
                            if done.expected_hash != [0u8; 32] && actual_hash != done.expected_hash
                            {
                                app.add_msg(
                                    "SYSTEM".into(),
                                    format!(
                                        "CRITICAL: BLAKE3 integrity mismatch for `{}` — discarded!",
                                        done.name
                                    ),
                                );
                                app.show_toast("File integrity check FAILED!", ToastLevel::Error);
                            } else if let Some(safe) = sanitize_filename(&done.name) {
                                if fs::create_dir_all("downloads").is_ok() {
                                    let out = Path::new("downloads").join(&safe);
                                    if fs::write(&out, &assembled).is_ok() {
                                        app.add_msg(
                                            "SYSTEM".into(),
                                            format!(
                                                "Download verified (BLAKE3 OK): `downloads/{}` ({} B)",
                                                safe,
                                                assembled.len()
                                            ),
                                        );
                                        app.show_toast(
                                            format!("Downloaded {}", safe),
                                            ToastLevel::Success,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn make_key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn make_click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[tokio::test]
    async fn test_unified_shortcuts_message_action_mode_and_ctrl_l_lock() {
        let mut app = AppState::new("ghost".into(), "A1B2C3D4".into(), "ops".into());
        app.is_demo_mode = true;
        app.channels = vec!["general".into(), "ops".into()];
        app.peers = vec!["Cipher".into(), "Valkyrie".into()];
        app.active_target = ConversationTarget::Channel("ops".into());
        app.add_msg_in_room(
            10,
            "Cipher".into(),
            "Kyber-1024 ratchet verified.".into(),
            MessageKind::Normal,
            None,
            ConversationTarget::Channel("ops".into()),
            None,
        );
        app.vault_available = true;
        app.vault_files = vec![("audit.md".into(), 128)];
        app.vault_state.select(Some(0));

        let mut vault: Option<HiddenVault> = None;
        let net_tx: Option<mpsc::Sender<NetCommand>> = None;
        let (ev_tx, _ev_rx) = mpsc::channel::<NetEvent>(32);
        let mut upload_queue = HashMap::new();
        let mut download_whitelist = HashSet::new();
        let mut pending_offers = HashMap::new();
        let mut behavior = BehaviorProfile::new();
        let mut last_typing = Instant::now() - Duration::from_secs(10);

        macro_rules! send_key {
            ($code:expr, $mods:expr) => {
                handle_key_event(
                    &mut app,
                    make_key($code, $mods),
                    &mut vault,
                    &net_tx,
                    &ev_tx,
                    &mut upload_queue,
                    &mut download_whitelist,
                    &mut pending_offers,
                    &mut behavior,
                    &mut last_typing,
                )
                .await
            };
        }

        // Ctrl+E toggles ANON mode
        assert!(!app.anon_mode);
        let _ = send_key!(KeyCode::Char('e'), KeyModifiers::CONTROL);
        assert!(app.anon_mode);

        // Ctrl+T cycles TTL (OFF -> 30s -> 5m -> 1h -> OFF)
        let _ = send_key!(KeyCode::Char('t'), KeyModifiers::CONTROL);
        assert_eq!(app.composer_ttl, Some(30));
        let _ = send_key!(KeyCode::Char('t'), KeyModifiers::CONTROL);
        assert_eq!(app.composer_ttl, Some(300));

        // Ctrl+B toggles Zen Sidebar
        app.sidebar_visible_last_frame = true;
        let _ = send_key!(KeyCode::Char('b'), KeyModifiers::CONTROL);
        assert_eq!(app.settings.sidebar_mode, crate::ui::SidebarMode::Hidden);

        // Ctrl+K opens Quick Switcher
        let _ = send_key!(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(app.active_modal, ActiveModal::CommandPalette);
        let _ = send_key!(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.active_modal, ActiveModal::None);

        // Ctrl+F opens Inline Search Bar, live filters, Tab cycles scope, Esc closes
        let _ = send_key!(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(app.inline_search_open);
        let _ = send_key!(KeyCode::Char('k'), KeyModifiers::NONE);
        let _ = send_key!(KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(app.search_matches.len(), 1);
        let _ = send_key!(KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(app.inline_search_scope, SearchScope::All);
        let _ = send_key!(KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.inline_search_open);

        // Up on empty composer enters Message Action Mode -> p pins, o inspects, r replies
        assert!(app.composer.is_empty());
        let _ = send_key!(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(app.selected_msg_index, Some(0));
        let _ = send_key!(KeyCode::Char('p'), KeyModifiers::NONE);
        assert!(app.pinned_ids.contains(&10));
        let _ = send_key!(KeyCode::Char('o'), KeyModifiers::NONE);
        assert_eq!(app.active_modal, ActiveModal::MessageInspect);
        let _ = send_key!(KeyCode::Esc, KeyModifiers::NONE);
        let _ = send_key!(KeyCode::Char('v'), KeyModifiers::NONE);
        assert_eq!(app.active_modal, ActiveModal::SafetyVerify);
        let _ = send_key!(KeyCode::Esc, KeyModifiers::NONE);
        let _ = send_key!(KeyCode::Char('r'), KeyModifiers::NONE);
        assert!(app.reply_to.is_some());
        assert_eq!(app.focus, Focus::Input);
        assert!(app.selected_msg_index.is_none());

        // Alt+2 opens Vault Studio and syncs live RAM preview; Ctrl+L locks & zeroizes preview!
        let _ = send_key!(KeyCode::Char('2'), KeyModifiers::ALT);
        assert_eq!(app.current_tab, Tab::Vault);
        sync_vault_live_preview(&mut app, &mut vault);
        assert!(app.vault_live_preview.is_some());

        let outcome = send_key!(KeyCode::Char('l'), KeyModifiers::CONTROL);
        assert!(matches!(outcome, KeyOutcome::LockAndSwitchHub));
        assert!(app.vault_live_preview.is_none());
    }

    #[test]
    fn test_mouse_clicks_on_selection_pills_composer_chips_and_lock_button() {
        let mut app = AppState::new("ghost".into(), "A1B2C3D4".into(), "ops".into());
        app.channels = vec!["general".into(), "ops".into()];
        app.peers = vec!["Cipher".into()];
        app.active_target = ConversationTarget::Channel("ops".into());
        app.add_msg_in_room(
            7,
            "Cipher".into(),
            "Click-test message payload.".into(),
            MessageKind::Normal,
            None,
            ConversationTarget::Channel("ops".into()),
            None,
        );
        app.selected_msg_index = Some(0);

        let backend = TestBackend::new(130, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();

        let mut scroll_norm = ScrollNormalizer::new();

        // Click `[◈ ANON]` composer chip
        let anon_rect = app
            .hit_areas
            .composer_chips
            .anon_chip
            .expect("anon chip hitbox");
        let _ = handle_mouse_event(
            &mut app,
            make_click(anon_rect.x + 1, anon_rect.y),
            &mut scroll_norm,
        );
        assert!(app.anon_mode);

        // Click `[p Pin]` SelectionBox pill -> emits RunCommand("/pin 7")
        let pin_rect = app
            .hit_areas
            .selection_pills
            .pin_pill
            .expect("pin pill hitbox");
        let res = handle_mouse_event(
            &mut app,
            make_click(pin_rect.x + 1, pin_rect.y),
            &mut scroll_norm,
        );
        assert!(matches!(res, MouseOutcome::RunCommand(ref c) if c == "/pin 7"));

        // Click `[r Reply]` SelectionBox pill -> sets Reply Banner
        let reply_rect = app
            .hit_areas
            .selection_pills
            .reply_pill
            .expect("reply pill hitbox");
        let _ = handle_mouse_event(
            &mut app,
            make_click(reply_rect.x + 1, reply_rect.y),
            &mut scroll_norm,
        );
        assert!(app.reply_to.is_some());

        // Add a reply message referencing #7, draw, and click its Quoted Reply Card -> jumps to #7!
        app.add_msg_in_room(
            8,
            "ghost".into(),
            "Replying right back!".into(),
            MessageKind::Normal,
            None,
            ConversationTarget::Channel("ops".into()),
            Some((7, "Cipher".into(), "Click-test message payload.".into())),
        );
        app.selected_msg_index = Some(1);
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let (jump_id, jump_rect) = app.hit_areas.reply_jump_rects[0];
        assert_eq!(jump_id, 7);
        let _ = handle_mouse_event(
            &mut app,
            make_click(jump_rect.x + 2, jump_rect.y),
            &mut scroll_norm,
        );
        assert_eq!(app.selected_msg_index, Some(0));

        // Click `[Lock]` in Room Header -> returns MouseOutcome::LockAndSwitchHub
        let lock_rect = app.hit_areas.room_lock_btn.expect("lock button hitbox");
        let res = handle_mouse_event(
            &mut app,
            make_click(lock_rect.x + 1, lock_rect.y),
            &mut scroll_norm,
        );
        assert!(matches!(res, MouseOutcome::LockAndSwitchHub));
    }

    #[tokio::test]
    async fn test_p0_anon_suppresses_typing_vault_dotfile_guard_and_edit_retract() {
        let mut app = AppState::new("Charlie".into(), "A1B2C3D4".into(), "ops".into());
        app.channels = vec!["general".into(), "ops".into()];
        app.active_target = ConversationTarget::Channel("ops".into());
        let mut vault: Option<HiddenVault> = None;
        let (net_tx_chan, mut net_rx) = mpsc::channel::<NetCommand>(32);
        let net_tx = Some(net_tx_chan);
        let (ev_tx, _ev_rx) = mpsc::channel::<NetEvent>(32);
        let mut upload_queue = HashMap::new();
        let mut download_whitelist = HashSet::new();
        let mut pending_offers = HashMap::new();
        let mut behavior = BehaviorProfile::new();
        let mut last_typing = Instant::now() - Duration::from_secs(10);

        // 1. When anon_mode is ON, typing must NEVER emit WireMessage::Typing.
        app.anon_mode = true;
        handle_key_event(
            &mut app,
            make_key(KeyCode::Char('h'), KeyModifiers::NONE),
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
            &mut last_typing,
        )
        .await;
        assert!(
            net_rx.try_recv().is_err(),
            "Typing indicator must not be sent while ANON mode is ON"
        );

        // When anon_mode is OFF, typing emits WireMessage::Typing normally
        app.anon_mode = false;
        handle_key_event(
            &mut app,
            make_key(KeyCode::Char('i'), KeyModifiers::NONE),
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
            &mut last_typing,
        )
        .await;
        assert!(
            matches!(
                net_rx.try_recv(),
                Ok(NetCommand::Send(WireMessage::Typing { .. }))
            ),
            "Typing indicator should fire normally when ANON mode is OFF"
        );

        // 2. /vault_del blocks protected system dotfiles
        app.vault_files = vec![(".isotope_profile.json".into(), 128)];
        execute_command(
            &mut app,
            "/vault_del .isotope_profile.json",
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
        )
        .await;
        assert_eq!(
            app.vault_files.len(),
            1,
            "Protected system dotfile must never be deleted"
        );

        // 3. Edit (`e`) and Retract (`x`) own message in Message Action Mode
        app.add_msg_in_room(
            42,
            "Charlie".into(),
            "Initial text".into(),
            MessageKind::Normal,
            None,
            ConversationTarget::Channel("ops".into()),
            None,
        );
        app.composer.clear();
        app.selected_msg_index = Some(0);
        handle_key_event(
            &mut app,
            make_key(KeyCode::Char('e'), KeyModifiers::NONE),
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
            &mut last_typing,
        )
        .await;
        assert_eq!(app.editing_msg_id, Some((42, "ops".into())));
        assert_eq!(app.composer.value(), "Initial text");
        app.composer.set_text("Edited text");
        handle_key_event(
            &mut app,
            make_key(KeyCode::Enter, KeyModifiers::NONE),
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
            &mut last_typing,
        )
        .await;
        assert!(app.messages[0].content.contains("Edited text"));
        assert!(matches!(
            net_rx.try_recv(),
            Ok(NetCommand::Send(WireMessage::MessageEdit {
                message_id: 42,
                ..
            }))
        ));

        app.selected_msg_index = Some(0);
        handle_key_event(
            &mut app,
            make_key(KeyCode::Char('x'), KeyModifiers::NONE),
            &mut vault,
            &net_tx,
            &ev_tx,
            &mut upload_queue,
            &mut download_whitelist,
            &mut pending_offers,
            &mut behavior,
            &mut last_typing,
        )
        .await;
        assert!(
            app.messages.is_empty(),
            "Retracted message must be removed locally"
        );
        assert!(matches!(
            net_rx.try_recv(),
            Ok(NetCommand::Send(WireMessage::MessageRetract {
                message_id: 42,
                ..
            }))
        ));
    }
}
