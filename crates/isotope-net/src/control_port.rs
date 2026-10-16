//! Async Tor ControlPort client (`ADD_ONION NEW:ED25519-V3` / `DEL_ONION`).
//!
//! Enables `isotope server` (both in the Big-Logo Setup TUI and `--headless --auto-onion`)
//! to automatically provision an ephemeral or persistent v3 `.onion` service through a
//! locally running Tor daemon (`127.0.0.1:9051`) without manually editing `torrc`.

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// Result of a successful `ADD_ONION` provisioning call.
#[derive(Debug, Clone)]
pub struct ProvisionedOnion {
    /// Full `.onion` hostname (without port), e.g. `abcd...xyz.onion`.
    pub onion_hostname: String,
    /// Service ID (hostname without `.onion`), used for `DEL_ONION`.
    pub service_id: String,
    /// Virtual onion port exposed to Tor clients.
    pub virtual_port: u16,
    /// Local loopback target port where ISOTOPE Hub listens.
    pub local_port: u16,
    /// Optional `ED25519-V3:<base64>` private key returned by Tor if requested.
    pub private_key: Option<String>,
}

impl ProvisionedOnion {
    pub fn address(&self) -> String {
        format!("{}:{}", self.onion_hostname, self.virtual_port)
    }
}

/// Authentication method for the local Tor ControlPort.
#[derive(Debug, Clone)]
pub enum ControlAuth {
    None,
    Password(String),
    CookieHex(String),
}

/// Active Tor ControlPort connection. Keeping this stream alive keeps an ephemeral
/// `ADD_ONION` alive (Tor automatically tears down ephemeral services on close unless `Detach`).
pub struct TorControlClient {
    reader: BufReader<tokio::net::tcp::OwnedReadHalf>,
    writer: tokio::net::tcp::OwnedWriteHalf,
}

impl TorControlClient {
    /// Connect to a Tor ControlPort (typically `127.0.0.1:9051`).
    pub async fn connect(control_addr: &str) -> Result<Self> {
        let stream = TcpStream::connect(control_addr)
            .await
            .with_context(|| format!("Failed to connect to Tor ControlPort at {control_addr}"))?;
        let (r, w) = stream.into_split();
        Ok(Self {
            reader: BufReader::new(r),
            writer: w,
        })
    }

    /// Authenticate with Tor ControlPort (auto-detects `PROTOCOLINFO` / cookie when `ControlAuth::None`).
    pub async fn authenticate(&mut self, auth: &ControlAuth) -> Result<()> {
        let cmd = match auth {
            ControlAuth::None => {
                // Attempt standard Tor cookie paths on Linux first, otherwise empty AUTHENTICATE.
                if let Some(hex_cookie) = read_default_tor_cookie() {
                    format!("AUTHENTICATE {hex_cookie}\r\n")
                } else {
                    "AUTHENTICATE \"\"\r\n".to_string()
                }
            }
            ControlAuth::Password(pw) => {
                let escaped = pw.replace('\\', "\\\\").replace('"', "\\\"");
                format!("AUTHENTICATE \"{escaped}\"\r\n")
            }
            ControlAuth::CookieHex(hex_c) => format!("AUTHENTICATE {}\r\n", hex_c.trim()),
        };

        let lines = self.send_command(&cmd).await?;
        if lines.last().is_some_and(|l| l.starts_with("250")) {
            Ok(())
        } else {
            bail!(
                "Tor ControlPort authentication failed: {}",
                lines.join(" | ")
            )
        }
    }

    /// Provision a new Tor v3 Onion Service forwarding `virtual_port` -> `127.0.0.1:local_port`.
    pub async fn add_onion(
        &mut self,
        virtual_port: u16,
        local_port: u16,
        existing_key: Option<&str>,
    ) -> Result<ProvisionedOnion> {
        let key_spec = existing_key.unwrap_or("NEW:ED25519-V3");
        let cmd = format!(
            "ADD_ONION {key_spec} Port={virtual_port},127.0.0.1:{local_port}\r\n"
        );
        let lines = self.send_command(&cmd).await?;
        parse_add_onion_reply(&lines, virtual_port, local_port)
    }

    /// Explicitly tear down a previously created onion service.
    pub async fn del_onion(&mut self, service_id: &str) -> Result<()> {
        let cmd = format!("DEL_ONION {service_id}\r\n");
        let lines = self.send_command(&cmd).await?;
        if lines.last().is_some_and(|l| l.starts_with("250")) {
            Ok(())
        } else {
            bail!("DEL_ONION failed: {}", lines.join(" | "))
        }
    }

    async fn send_command(&mut self, cmd: &str) -> Result<Vec<String>> {
        self.writer.write_all(cmd.as_bytes()).await?;
        self.writer.flush().await?;
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let n = self.reader.read_line(&mut line).await?;
            if n == 0 {
                bail!("Tor ControlPort closed connection unexpectedly");
            }
            let trimmed = line.trim_end_matches(['\r', '\n']).to_string();
            let is_final = trimmed.len() >= 4 && trimmed.as_bytes()[3] == b' ';
            lines.push(trimmed);
            if is_final || lines.len() > 64 {
                break;
            }
        }
        Ok(lines)
    }
}

pub fn parse_add_onion_reply(
    lines: &[String],
    virtual_port: u16,
    local_port: u16,
) -> Result<ProvisionedOnion> {
    if !lines.last().is_some_and(|l| l.starts_with("250")) {
        bail!("Tor ADD_ONION rejected: {}", lines.join(" | "));
    }
    let mut service_id = None;
    let mut private_key = None;
    for line in lines {
        let body = line.get(4..).unwrap_or("");
        if let Some(id) = body.strip_prefix("ServiceID=") {
            service_id = Some(id.trim().to_string());
        } else if let Some(pk) = body.strip_prefix("PrivateKey=") {
            private_key = Some(pk.trim().to_string());
        }
    }
    let sid = service_id.ok_or_else(|| anyhow!("Tor ADD_ONION reply missing ServiceID"))?;
    Ok(ProvisionedOnion {
        onion_hostname: format!("{sid}.onion"),
        service_id: sid,
        virtual_port,
        local_port,
        private_key,
    })
}

fn read_default_tor_cookie() -> Option<String> {
    for path in [
        "/run/tor/control.authcookie",
        "/var/run/tor/control.authcookie",
        "/var/lib/tor/control_auth_cookie",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() && bytes.len() <= 64 {
                return Some(hex::encode(bytes));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn control_port_mock_add_and_del_onion() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let mock = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let (r, mut w) = sock.into_split();
            let mut reader = BufReader::new(r);
            let mut line = String::new();

            // AUTHENTICATE
            reader.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("AUTHENTICATE"));
            w.write_all(b"250 OK\r\n").await.unwrap();

            // ADD_ONION
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.contains("ADD_ONION NEW:ED25519-V3 Port=7878,127.0.0.1:7878"));
            w.write_all(
                b"250-ServiceID=isotopetestv3serviceid56charsaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n\
                  250-PrivateKey=ED25519-V3:FAKEKEYDATA\r\n\
                  250 OK\r\n",
            )
            .await
            .unwrap();

            // DEL_ONION
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("DEL_ONION isotopetestv3serviceid"));
            w.write_all(b"250 OK\r\n").await.unwrap();
        });

        let mut client = TorControlClient::connect(&addr.to_string()).await.unwrap();
        client
            .authenticate(&ControlAuth::Password("secret".into()))
            .await
            .unwrap();
        let onion = client.add_onion(7878, 7878, None).await.unwrap();
        assert!(onion.onion_hostname.ends_with(".onion"));
        assert_eq!(onion.private_key.as_deref(), Some("ED25519-V3:FAKEKEYDATA"));
        client.del_onion(&onion.service_id).await.unwrap();
        mock.await.unwrap();
    }
}
