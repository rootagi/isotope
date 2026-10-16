use tokio::io::{AsyncReadExt, AsyncWriteExt};
use anyhow::{Result, bail, Context};
use isotope_protocol::HttpWrapper;

/// Maximum permitted HTTP body size (Noise protocol max message size is 65,535 bytes).
/// Prevents OOM DoS attacks via maliciously huge `Content-Length` headers.
pub const MAX_HTTP_BODY_SIZE: usize = 65_536;
pub const MAX_HTTP_HEADER_SIZE: usize = 2_048;

pub async fn write_http_request<W>(stream: &mut W, data: &[u8]) -> Result<()>
where
    W: AsyncWriteExt + Unpin,
{
    let packet = HttpWrapper::wrap_request(data);
    stream.write_all(&packet).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn write_http_response<W>(stream: &mut W, data: &[u8]) -> Result<()>
where
    W: AsyncWriteExt + Unpin,
{
    let packet = HttpWrapper::wrap_response(data);
    stream.write_all(&packet).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn read_http_message<R>(stream: &mut R) -> Result<Vec<u8>>
where
    R: AsyncReadExt + Unpin,
{
    let mut header_buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];

    loop {
        if stream.read_exact(&mut byte).await.is_err() {
            bail!("Connection closed while reading headers");
        }
        header_buf.push(byte[0]);

        if header_buf.len() > MAX_HTTP_HEADER_SIZE {
            bail!("HTTP Headers too large (> {} bytes)", MAX_HTTP_HEADER_SIZE);
        }

        if header_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }

    let header_str = String::from_utf8_lossy(&header_buf);

    let content_length = header_str
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|line| line.split(':').nth(1))
        .and_then(|val| val.trim().parse::<usize>().ok())
        .context("Missing or Invalid Content-Length")?;

    if content_length > MAX_HTTP_BODY_SIZE {
        bail!(
            "HTTP Content-Length {} exceeds maximum allowed size {}",
            content_length,
            MAX_HTTP_BODY_SIZE
        );
    }

    let mut body = vec![0u8; content_length];
    stream.read_exact(&mut body).await?;

    Ok(body)
}
