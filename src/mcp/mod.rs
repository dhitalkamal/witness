//! mcp server: lets ai agents call witness as a tool over stdio.

pub mod protocol;
pub mod tools;

use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// serve until stdin closes. stdout carries only mcp messages; logs go to stderr.
pub async fn serve<T: protocol::Tools>(tools: T) -> Result<()> {
    let mut input = BufReader::new(tokio::io::stdin());
    let mut out = tokio::io::stdout();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input.read_until(b'\n', &mut buf).await? == 0 {
            return Ok(());
        }
        // bytes, not lines(): invalid utf-8 must become a parse error reply, not end the server
        let line = String::from_utf8_lossy(&buf);
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = protocol::handle(&line, &tools).await {
            out.write_all(reply.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
}
