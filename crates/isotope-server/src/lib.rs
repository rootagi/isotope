pub mod state;
pub mod handshake;
pub mod router;
pub mod admin;

pub use router::set_tui_stdout_suppressed;

use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::Duration;
use dashmap::DashMap;
use std::sync::Arc;
use std::time::Instant;
use anyhow::Result;
use tracing::{warn, error};
use crossterm::style::Stylize;

use isotope_crypto::{Identity, validate_password};
use state::{ServerState, load_disk_state};
use router::handle_client;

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
    println!("   {} {}", "► VERSION :".dim(), "6.1.0 (POST-QUANTUM KYBER-1024)".cyan());
    println!("   {} {}", "► LISTEN  :".dim(), format!("127.0.0.1:{}", port).yellow());
    println!("   {} {}", "► SERVER  :".dim(), fingerprint.green());
    println!("   {} {}", "► STATUS  :".dim(), "ONLINE & SECURE".green().bold());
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

/// Configuration for launching an ISOTOPE v6.0 Zero-Knowledge Hub (interactive TUI or headless).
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

