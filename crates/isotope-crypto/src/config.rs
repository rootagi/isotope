use crate::defaults::*;

use serde::{Deserialize, Serialize};


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub network: NetworkConfig,
    pub crypto: CryptoConfig,
    pub ui: UiConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub socks_proxy: String,
    pub handshake_timeout_sec: u64,
    pub read_timeout_sec: u64,
    pub jitter_min_ms: u64,
    pub jitter_max_ms: u64,
}

