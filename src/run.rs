//! one check run from an opened page to a written receipt, shared by the cli
//! and the mcp tool so both produce the same evidence.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::cdp::{Browser, CdpPage};
use crate::check::{self, FactResult, Page};
use crate::domain::{Fact, Verdict};
use crate::receipt::{Receipt, now_ms};

/// where the facts came from; decides whether a pass counts as evidence
pub const INDEPENDENT: &str = "independent";
pub const SELF_WRITTEN: &str = "self-written";

pub struct Run<'a> {
    pub mode: &'static str,
    pub url_requested: Option<String>,
    pub facts: &'a [Fact],
    pub facts_source: &'static str,
    pub receipts: &'a Path,
    pub started_unix_ms: u128,
}

pub struct Checked {
    pub results: Vec<FactResult>,
    pub verdict: Verdict,
    pub receipt: PathBuf,
}

/// check the opened page, release the browser, write the receipt.
/// the browser is closed (owned) or detached (attached) on every path.
pub async fn finish(browser: Browser, opened: Result<CdpPage>, run: Run<'_>) -> Result<Checked> {
    let mut page = match opened {
        Ok(p) => p,
        Err(e) => {
            browser.close().await;
            return Err(e);
        }
    };
    // None when the wait itself failed; the check still runs and the receipt says so
    let page_settled = page.settle().await.ok();
    let (results, verdict) = check::run(&mut page, run.facts).await;
    let url_final = page.url().await.ok();
    let dom_sha256 = page.dom_sha256().await.ok();
    browser.close().await;

    let receipt = Receipt {
        witness_version: env!("CARGO_PKG_VERSION"),
        mode: run.mode,
        facts_source: run.facts_source,
        url_requested: run.url_requested,
        url_final,
        dom_sha256,
        page_settled,
        started_unix_ms: run.started_unix_ms,
        finished_unix_ms: now_ms(),
        verdict,
        facts: results.clone(),
    };
    let path = receipt.write_to(run.receipts)?;
    Ok(Checked {
        results,
        verdict,
        receipt: path,
    })
}
