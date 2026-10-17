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

