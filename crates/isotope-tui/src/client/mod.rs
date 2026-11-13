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
            let _ = ev_tx.send(NetEvent::Status(format!("RETRYING ({}s)", delay))).await;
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
            .build_initiator()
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
            let msg = timeout(Duration::from_secs(HANDSHAKE_TIMEOUT_SEC), read_packet(&mut stream)).await??;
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
            let wire_buf = timeout(Duration::from_secs(HANDSHAKE_TIMEOUT_SEC), read_packet(&mut stream)).await??;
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
            .send(NetEvent::Log("Quantum shield established (Noise_XX + Kyber-1024).".into()))
            .await;
        let _ = ev_tx
            .send(NetEvent::Toast("Connected · Kyber-1024 active".into(), ToastLevel::Success))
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
                if hb_tx.send(NetCommand::Send(WireMessage::Heartbeat)).await.is_err() {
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
                let needs = rekey_sess
                    .lock()
                    .map(|l| l.needs_rekey())
                    .unwrap_or(false);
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
                    let Ok(mut lock) = sess_read.lock() else { break };
                    match lock.decrypt(&wire) {
                        Ok(p) => (p, lock.rekey_epoch, lock.messages_until_rekey()),
                        Err(_) => break, // Fatal AEAD tamper/desync -> reconnect
                    }
                };

                let Ok(pkt) = IsotopePacket::from_bytes(&plain) else { continue };
                let Ok(msg) = bincode::deserialize::<WireMessage>(&pkt.payload) else { continue };

                match msg {
                    WireMessage::Heartbeat | WireMessage::Dummy { .. } => {}
                    WireMessage::PQRekeyFinish { ciphertext } => {
                        let sk_opt = read_sk.lock().ok().and_then(|mut g| g.take());
                        if let Some(sk) = sk_opt {
                            if let Ok(ct) = Ciphertext::from_bytes(&ciphertext) {
                                let ss = decapsulate(&ct, &sk);
                                let ss_bytes = ss.as_bytes().to_vec();
                                let new_epoch = {
                                    let Ok(mut lock) = sess_read.lock() else { break };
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

