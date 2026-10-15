use std::net::SocketAddr;
use anyhow::{Result, bail, Context};

pub fn parse_onion_address(addr: &str) -> Result<(String, u16)> {
    parse_target_address(addr, false)
}

