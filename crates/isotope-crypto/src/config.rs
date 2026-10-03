use crate::defaults::*;

use serde::{Deserialize, Serialize};


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub network: NetworkConfig,
    pub crypto: CryptoConfig,
    pub ui: UiConfig,
}

