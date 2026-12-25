pub mod admin;
pub mod handshake;
pub mod router;
pub mod state;

pub use router::set_tui_stdout_suppressed;

use anyhow::Result;
use crossterm::style::Stylize;
use dashmap::DashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::Duration;
use tracing::{error, warn};

use isotope_crypto::{validate_password, Identity};
use router::handle_client;
use state::{load_disk_state, ServerState};

const MAX_CONCURRENT_CONNECTIONS: usize = 256;
const LOGO_COMPACT: &str = include_str!("../assets/logo_compact.txt");

fn print_banner(port: u16, fingerprint: &str) {
    print!("\x1B[2J\x1B[1;1H");
    println!();
    for line in LOGO_COMPACT.lines() {
        println!("   {}", line.cyan());
    }
    println!();
    println!("   {}", "I S O T O P E   H U B".white().bold());
    println!(
        "   {} {}",
        "► VERSION :".dim(),
        "0.1.0 (POST-QUANTUM KYBER-1024)".cyan()
    );
    println!(
        "   {} {}",
        "► LISTEN  :".dim(),
        format!("127.0.0.1:{}", port).yellow()
    );
    println!("   {} {}", "► SERVER  :".dim(), fingerprint.green());
    println!(
        "   {} {}",
        "► STATUS  :".dim(),
        "ONLINE & SECURE".green().bold()
    );
    println!(
        "   {}",
        "────────────────────────────────────────────────────────────".dim()
    );
    println!();
}

pub async fn run(port: u16, identity_path: String, admin_fps: Vec<String>) -> Result<()> {
    let id = if std::path::Path::new(&identity_path).exists() {
        println!("Enter password for server identity:");
        let pass = rpassword::read_password()?;
        Identity::load(&identity_path, &pass)?
    } else {
        println!("Creating new server identity...");
        println!("Set password (min 8 chars, 1 uppercase, 1 digit):");
        let pass = rpassword::read_password()?;
        validate_password(&pass)?;
        println!("Confirm password:");
        let confirm = rpassword::read_password()?;
        if pass != confirm {
            anyhow::bail!("Passwords do not match");
        }
        println!("Set duress password (distinct from real password):");
        let duress = rpassword::read_password()?;
        validate_password(&duress)?;

        Identity::setup_dual(&identity_path, &pass, &duress)?;
        Identity::load(&identity_path, &pass)?
    };

    let fp = id.fingerprint();
    print_banner(port, &fp);

    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    run_with_listener(listener, id, admin_fps, true).await
}

/// Configuration for launching an ISOTOPE v0.1.0 Zero-Knowledge Hub (interactive TUI or headless).
#[derive(Debug, Clone)]
pub struct HubConfig {
    pub bind_addr: String,
    pub port: u16,
    pub admin_fps: Vec<String>,
    pub persist_state: bool,
    pub auto_onion: bool,
    pub tor_control_addr: String,
    pub tor_control_password: Option<String>,
    pub default_channel: String,
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1".into(),
            port: 7878,
            admin_fps: Vec::new(),
            persist_state: true,
            auto_onion: false,
            tor_control_addr: "127.0.0.1:9051".into(),
            tor_control_password: None,
            default_channel: "general".into(),
        }
    }
}

/// Live handle to a running ISOTOPE Hub used by the Server Operations TUI Dashboard.
pub struct HubHandle {
    pub state: Arc<ServerState>,
    pub local_addr: std::net::SocketAddr,
    pub fingerprint: String,
    pub onion: Option<isotope_net::ProvisionedOnion>,
    pub tor_warning: Option<String>,
    pub default_channel: String,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    _tor_guard: Option<isotope_net::TorControlClient>,
}

impl HubHandle {
    /// Shareable `isotope://<addr>?fp=<fp>&ch=<ch>` invite URI.
    pub fn invite_uri(&self) -> String {
        let addr = self
            .onion
            .as_ref()
            .map(|o| o.address())
            .unwrap_or_else(|| self.local_addr.to_string());
        format!(
            "isotope://{}?fp={}&ch={}",
            addr,
            self.fingerprint,
            self.default_channel.trim_start_matches('#')
        )
    }

    /// Trigger graceful Hub shutdown (and close Tor ControlPort ephemeral onion if active).
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self._tor_guard.take();
    }
}

/// Spawn a live ISOTOPE Zero-Knowledge Hub on a background Tokio task, optionally
/// provisioning a Tor v3 `.onion` service via ControlPort.
pub async fn spawn_hub(cfg: HubConfig, id: Identity) -> Result<HubHandle> {
    let listener = TcpListener::bind((cfg.bind_addr.as_str(), cfg.port)).await?;
    let local_addr = listener.local_addr()?;
    let fp = id.fingerprint();

    let blacklist_map = DashMap::new();
    let admin_map = DashMap::new();
    if cfg.persist_state {
        let disk = load_disk_state().await;
        for (k, v) in disk.blacklist {
            blacklist_map.insert(k, v);
        }
        for (k, v) in disk.admins {
            admin_map.insert(k, v);
        }
    }
    admin_map.insert(fp.clone(), true);
    for admin_fp in &cfg.admin_fps {
        if !admin_fp.trim().is_empty() {
            admin_map.insert(admin_fp.trim().to_string(), true);
        }
    }

    let state = Arc::new(ServerState::new(blacklist_map, admin_map));
    state.push_log(
        "●",
        "BOOT",
        format!(
            "Zero-Knowledge Hub listening on `{}` · Cipher `Noise_XX + Kyber-1024`",
            local_addr
        ),
    );

    let mut onion = None;
    let mut tor_guard = None;
    let mut tor_warning = None;

    if cfg.auto_onion {
        match isotope_net::TorControlClient::connect(&cfg.tor_control_addr).await {
            Ok(mut ctl) => {
                let auth = match &cfg.tor_control_password {
                    Some(pw) if !pw.is_empty() => isotope_net::ControlAuth::Password(pw.clone()),
                    _ => isotope_net::ControlAuth::None,
                };
                match ctl.authenticate(&auth).await {
                    Ok(()) => match ctl
                        .add_onion(local_addr.port(), local_addr.port(), None)
                        .await
                    {
                        Ok(prov) => {
                            state.push_log(
                                "◆",
                                "TOR",
                                format!("Provisioned Tor v3 onion service `{}`", prov.address()),
                            );
                            onion = Some(prov);
                            tor_guard = Some(ctl);
                        }
                        Err(e) => {
                            let msg = format!("ADD_ONION rejected: `{e}`");
                            state.push_log("!", "TOR", msg.clone());
                            tor_warning = Some(msg);
                        }
                    },
                    Err(e) => {
                        let msg = format!("Tor ControlPort auth failed: `{e}`");
                        state.push_log("!", "TOR", msg.clone());
                        tor_warning = Some(msg);
                    }
                }
            }
            Err(e) => {
                let msg = format!(
                    "Tor ControlPort unreachable at `{}` — Hub remains reachable locally (`{e}`)",
                    cfg.tor_control_addr
                );
                state.push_log("!", "TOR", msg.clone());
                tor_warning = Some(msg);
            }
        }
    }

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let state_task = state.clone();
    let id = Arc::new(id);
    let conn_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    state_task.push_log("○", "STOP", "Graceful Hub shutdown requested".into());
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, addr)) => {
                            if !addr.ip().is_loopback() {
                                let ip = addr.ip();
                                let mut allowed = true;
                                let mut attempts = state_task
                                    .connection_attempts
                                    .entry(ip)
                                    .or_insert((0, Instant::now()));
                                if attempts.1.elapsed() > Duration::from_secs(60) {
                                    *attempts = (1, Instant::now());
                                } else {
                                    attempts.0 += 1;
                                    if attempts.0 > 30 {
                                        allowed = false;
                                    }
                                }
                                drop(attempts);
                                if !allowed {
                                    state_task.push_log("!", "DOS", format!("Rate-limited connection burst from `{addr}`"));
                                    continue;
                                }
                            }
                            let Ok(permit) = conn_semaphore.clone().try_acquire_owned() else {
                                state_task.push_log("!", "CAP", format!("Max concurrent limit hit for `{addr}`"));
                                continue;
                            };
                            let id_clone = id.clone();
                            let st = state_task.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                if let Err(e) = handle_client(stream, id_clone, st.clone(), addr).await {
                                    if !e.to_string().contains("closed normally") {
                                        st.push_log("✗", "ERR", format!("Peer `{addr}` handshake/session error: `{e}`"));
                                    }
                                }
                            });
                        }
                        Err(e) => {
                            state_task.push_log("✗", "NET", format!("Listener accept error: `{e}`"));
                        }
                    }
                }
            }
        }
    });

    Ok(HubHandle {
        state,
        local_addr,
        fingerprint: fp,
        onion,
        tor_warning,
        default_channel: cfg.default_channel,
        shutdown_tx: Some(shutdown_tx),
        _tor_guard: tor_guard,
    })
}

/// Core accept loop separated from interactive password prompting so tests and
/// embedded deployments can launch a real server on an ephemeral port.
pub async fn run_with_listener(
    listener: TcpListener,
    id: Identity,
    admin_fps: Vec<String>,
    persist_state: bool,
) -> Result<()> {
    let fp = id.fingerprint();
    let blacklist_map = DashMap::new();
    let admin_map = DashMap::new();

    if persist_state {
        let disk = load_disk_state().await;
        for (k, v) in disk.blacklist {
            blacklist_map.insert(k, v);
        }
        for (k, v) in disk.admins {
            admin_map.insert(k, v);
        }
    }

    admin_map.insert(fp, true);
    for admin_fp in admin_fps {
        if !admin_fp.trim().is_empty() {
            admin_map.insert(admin_fp.trim().to_string(), true);
        }
    }

    let state = Arc::new(ServerState::new(blacklist_map, admin_map));
    let conn_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    let id = Arc::new(id);

    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                // Only apply per-IP rate limiting to non-loopback peers; Tor Onion Service
                // traffic always arrives from 127.0.0.1 and is bounded by the concurrent semaphore
                // + post-handshake fingerprint checks so one user cannot DoS the entire hub.
                if !addr.ip().is_loopback() {
                    let ip = addr.ip();
                    let mut allowed = true;
                    let mut attempts = state
                        .connection_attempts
                        .entry(ip)
                        .or_insert((0, Instant::now()));
                    if attempts.1.elapsed() > Duration::from_secs(60) {
                        *attempts = (1, Instant::now());
                    } else {
                        attempts.0 += 1;
                        if attempts.0 > 30 {
                            allowed = false;
                        }
                    }
                    drop(attempts);

                    if !allowed {
                        warn!("{} | ⚠️ Throttled (DoS Protection)", addr);
                        continue;
                    }
                }

                let Ok(permit) = conn_semaphore.clone().try_acquire_owned() else {
                    warn!("{} | ⚠️ Max concurrent connections reached", addr);
                    continue;
                };

                let id_clone = id.clone();
                let state_clone = state.clone();

                tokio::spawn(async move {
                    let _permit = permit;
                    if let Err(e) = handle_client(stream, id_clone, state_clone, addr).await {
                        if !e.to_string().contains("closed normally") {
                            warn!("{} | ❌ Error: {}", addr, e);
                        }
                    }
                });
            }
            Err(e) => error!("Listener Accept Error: {}", e),
        }
    }
}
