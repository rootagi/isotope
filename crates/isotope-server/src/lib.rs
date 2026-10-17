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

