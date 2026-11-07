//! mcp server: lets ai agents call witness as a tool over stdio.

pub mod protocol;
pub mod tools;

use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// serve until stdin closes. stdout carries only mcp messages; logs go to stderr.
pub async fn serve<T: protocol::Tools>(tools: T) -> Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = protocol::handle(&line, &tools).await {
            out.write_all(reply.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
    Ok(())
}
