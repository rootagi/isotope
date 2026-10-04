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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CryptoConfig {
    pub wire_packet_size: usize,
    pub pq_tag_size: usize,
    pub plaintext_size: usize,
    pub default_id_file: String,
    pub argon2_memory_kib: u32,
    pub argon2_iterations: u32,
    pub argon2_parallelism: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    pub max_messages: usize,
    pub max_system_logs: usize,
}

