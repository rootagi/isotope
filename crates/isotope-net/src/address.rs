use anyhow::{bail, Context, Result};
use std::net::SocketAddr;

pub fn parse_onion_address(addr: &str) -> Result<(String, u16)> {
    parse_target_address(addr, false)
}

/// Parses `host:port`. Unless `allow_direct` is explicitly enabled (for local dev/testing),
/// only `.onion` addresses are accepted to prevent accidental cleartext IP leaks.
pub fn parse_target_address(addr: &str, allow_direct: bool) -> Result<(String, u16)> {
    let (host, port_str) = addr
        .rsplit_once(':')
        .context("Address format must be hostname.onion:port")?;
    let port = port_str.parse::<u16>().context("Invalid port number")?;

    if host.is_empty() {
        bail!("Host cannot be empty");
    }

    if !allow_direct && !host.ends_with(".onion") {
        bail!("Host must be a .onion address (pass --direct for local loopback testing)");
    }

    if allow_direct && !host.ends_with(".onion") {
        let is_local =
            host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1";
        if !is_local {
            bail!("--direct is restricted to localhost / 127.0.0.1 to protect OPSEC");
        }
    }

    Ok((host.to_string(), port))
}

/// Parse a comma-separated list of SOCKS5 proxy addresses for single- or multi-hop routing.
pub fn parse_proxy_chain(spec: &str) -> Result<Vec<SocketAddr>> {
    let mut proxies = Vec::new();
    for part in spec.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let addr: SocketAddr = trimmed
            .parse()
            .with_context(|| format!("Invalid SOCKS5 proxy address: '{}'", trimmed))?;
        proxies.push(addr);
    }
    if proxies.is_empty() {
        bail!("Proxy list cannot be empty");
    }
    Ok(proxies)
}
