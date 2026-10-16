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

