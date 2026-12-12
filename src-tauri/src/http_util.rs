//! HTTP/1.1 parsing helpers shared by the LAN sync server and the agent API.

use std::collections::HashMap;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncReadExt};

pub(crate) const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;
pub(crate) const MAX_HEADER_COUNT: usize = 64;
pub(crate) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) async fn read_limited_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<String, String> {
    use tokio::io::AsyncBufReadExt;
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|e| format!("Socket read error: {e}"))?;
        if available.is_empty() {
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > MAX_REQUEST_LINE_BYTES {
                return Err("HTTP header line too large".to_string());
            }
            buf.extend_from_slice(&available[..=pos]);
            reader.consume(pos + 1);
            break;
        }
        if buf.len() + available.len() > MAX_REQUEST_LINE_BYTES {
            return Err("HTTP header line too large".to_string());
        }
        let len = available.len();
        buf.extend_from_slice(available);
        reader.consume(len);
    }
    let text = String::from_utf8(buf).map_err(|_| "Non-UTF8 HTTP header".to_string())?;
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

pub(crate) async fn read_post_body<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    headers: &HashMap<String, String>,
    max_bytes: usize,
) -> Result<Vec<u8>, (u16, String)> {
    if headers.contains_key("transfer-encoding") {
        return Err((411, "Chunked request bodies are not supported".to_string()));
    }
    let len = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > max_bytes {
        return Err((413, "Request body too large".to_string()));
    }
    let mut body = vec![0u8; len];
    tokio::time::timeout(HEADER_READ_TIMEOUT, reader.read_exact(&mut body))
        .await
        .map_err(|_| (408, "Request body timeout".to_string()))?
        .map_err(|e| (400, format!("Failed reading request body: {e}")))?;
    Ok(body)
}

/// Discards a bounded request body so an early error reply is not lost to a
/// Windows reset (close with unread inbound data).
pub(crate) async fn drain_body<R: AsyncBufRead + Unpin>(reader: &mut R) {
    let mut buf = [0u8; 8192];
    for _ in 0..8 {
        match tokio::time::timeout(Duration::from_millis(250), reader.read(&mut buf)).await {
            Ok(Ok(read)) if read > 0 => {}
            _ => break,
        }
    }
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_matches_equal_slices_only() {
        assert!(constant_time_eq(b"token", b"token"));
        assert!(!constant_time_eq(b"token", b"tokeN"));
        assert!(!constant_time_eq(b"token", b"token "));
    }
}
