//! ISOTOPE v6.1.0 — Minimal CLI Entrypoint
//!
//! All passwords, identity creation, Ghost sessions, Shamir recovery, Hub bookmarks,
//! `.onion` addresses, and Server setup run interactively inside ISOTOPE's Big-Logo TUI
//! (preventing secrets from ever leaking into shell history or `/proc/<pid>/cmdline`).

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use isotope_crypto::Identity;
use isotope_server::{spawn_hub, HubConfig};
use isotope_tui::client;
use isotope_tui::ui::wizards::run_server_tui;

#[derive(Parser)]
#[command(
    name = "isotope",
    version = "6.1.0",
    about = "ISOTOPE — Zero-Knowledge Post-Quantum Secure Messenger over Tor",
    long_about = "ISOTOPE v6.1.0\n\nLaunch `isotope` (or `isotope client`) for the interactive Big-Logo TUI login, vault unlock, and Hub connection wizard, or `isotope server` for the Hub Setup & Live Operations Dashboard."
)]
struct Cli {
    /// Custom profile / vault directory (defaults to ~/.isotope)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Launch the interactive Client TUI (default when running `isotope` with no subcommand)
    Client,
    /// Launch the Hub Server Setup & Live Operations Dashboard (or --headless for VPS/systemd)
    Server {
        /// Run unattended without a TUI (for VPS / systemd / Docker deployments)
        #[arg(long)]
        headless: bool,
        /// Bind address in headless mode (default: 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// Listen port in headless mode (default: 7878)
        #[arg(short, long, default_value_t = 7878)]
        port: u16,
        /// Auto-provision a Tor v3 .onion via local ControlPort (127.0.0.1:9051) in headless mode
        #[arg(long)]
        auto_onion: bool,
    },
    /// Launch instant offline Demo mode (no Tor or Hub required)
    Demo,
}

fn resolve_data_dir(custom: Option<PathBuf>) -> PathBuf {
    if let Some(p) = custom {
        return p;
    }
    dirs::home_dir()
        .map(|h| h.join(".isotope"))
        .unwrap_or_else(|| PathBuf::from(".isotope"))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .init();

    let cli = Cli::parse();
    let data_dir = resolve_data_dir(cli.data_dir);

    match cli.command {
        None | Some(Commands::Client) => {
            client::run_interactive(data_dir).await?;
        }
        Some(Commands::Demo) => {
            client::run_demo("Operative".into(), "general".into()).await?;
        }
        Some(Commands::Server {
            headless,
            bind,
            port,
            auto_onion,
        }) => {
            if headless {
                let _ = std::fs::create_dir_all(&data_dir);
                let id = Identity::generate_ephemeral()?;
                let cfg = HubConfig {
                    bind_addr: bind,
                    port,
                    auto_onion,
                    persist_state: true,
                    ..HubConfig::default()
                };
                let mut hub = spawn_hub(cfg, id).await?;
                println!("ISOTOPE v6.1.0 Zero-Knowledge Hub ONLINE");
                println!("  Listen : {}", hub.local_addr);
                if let Some(ref onion) = hub.onion {
                    println!("  Onion  : {}", onion.address());
                } else if let Some(ref w) = hub.tor_warning {
                    println!("  Tor    : {w}");
                }
                println!("  Hub FP : {}", hub.fingerprint);
                println!("  Invite : {}", hub.invite_uri());
                tokio::signal::ctrl_c().await?;
                hub.shutdown();
            } else {
                run_server_tui(&data_dir).await?;
            }
        }
    }

    Ok(())
}
