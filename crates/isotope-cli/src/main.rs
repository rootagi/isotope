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

