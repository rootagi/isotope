//! Async Tor ControlPort client (`ADD_ONION NEW:ED25519-V3` / `DEL_ONION`).
//!
//! Enables `isotope server` (both in the Big-Logo Setup TUI and `--headless --auto-onion`)
//! to automatically provision an ephemeral or persistent v3 `.onion` service through a
//! locally running Tor daemon (`127.0.0.1:9051`) without manually editing `torrc`.

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

