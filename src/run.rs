//! one check run from an opened page to a written receipt, shared by the cli
//! and the mcp tool so both produce the same evidence.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::cdp::popup::Blocked;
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
    /// Some(false): the page kept changing; None: settling could not be measured
    pub page_settled: Option<bool>,
    pub page_changed: bool,
    /// a popup froze the tab, or a fresh load landed elsewhere; every fact is unknown
    pub blocked: Option<String>,
}

/// what one look at the page found, before the receipt is written
struct Looked {
    results: Vec<FactResult>,
    verdict: Verdict,
    page_settled: Option<bool>,
    settle_error: Option<String>,
    url_before: Option<String>,
    url_final: Option<String>,
    dom_sha256: Option<String>,
    blocked: Option<String>,
}

/// every fact unknown: a popup froze the tab, or a fresh load landed elsewhere
fn blocked(facts: &[Fact], why: &Blocked) -> Looked {
    let results = facts
        .iter()
        .map(|f| FactResult {
            fact: f.clone(),
            verdict: Verdict::Unknown,
            evidence: None,
            detail: Some(why.0.clone()),
        })
        .collect();
    Looked {
        results,
        verdict: Verdict::Unknown,
        page_settled: None,
        settle_error: None,
        url_before: None,
        url_final: None,
        dom_sha256: None,
        blocked: Some(why.0.clone()),
    }
}

async fn look(page: &mut CdpPage, facts: &[Fact]) -> Looked {
    // a failed wait is recorded with its reason; the check still runs
    let (page_settled, settle_error) = match page.settle().await {
        Ok(settled) => (Some(settled), None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let url_before = page.url().await.ok();
    let (results, verdict) = check::run(page, facts).await;
    Looked {
        results,
        verdict,
        page_settled,
        settle_error,
        url_before,
        url_final: page.url().await.ok(),
        dom_sha256: page.dom_sha256().await.ok(),
        blocked: None,
    }
}

/// check the opened page, release the browser, write the receipt.
/// the browser is closed (owned) or detached (attached) on every path.
pub async fn finish(browser: Browser, opened: Result<CdpPage>, run: Run<'_>) -> Result<Checked> {
    // a popup freezes the tab: report unknown at once instead of letting
    // every read wait out its timeout
    let l = match opened {
        Ok(mut page) => {
            let mut popup = page.popups();
            tokio::select! {
                l = look(&mut page, run.facts) => l,
                why = popup.opened() => blocked(run.facts, &why),
            }
        }
        Err(e) => match e.downcast::<Blocked>() {
            Ok(why) => blocked(run.facts, &why),
            Err(e) => {
                browser.close().await;
                return Err(e);
            }
        },
    };
    browser.close().await;
    let (verdict, page_changed) = match l.blocked {
        // no urls were read; the popup already explains the unknown
        Some(_) => (Verdict::Unknown, false),
        None => guard_navigation(l.verdict, l.url_before.as_deref(), l.url_final.as_deref()),
    };

    let receipt = Receipt {
        witness_version: env!("CARGO_PKG_VERSION"),
        mode: run.mode,
        facts_source: run.facts_source,
        url_requested: run.url_requested,
        url_final: l.url_final,
        dom_sha256: l.dom_sha256,
        page_settled: l.page_settled,
        settle_error: l.settle_error,
        page_changed,
        blocked: l.blocked.clone(),
        started_unix_ms: run.started_unix_ms,
        finished_unix_ms: now_ms(),
        verdict,
        facts: l.results.clone(),
    };
    let path = receipt.write_to(run.receipts)?;
    Ok(Checked {
        results: l.results,
        verdict,
        receipt: path,
        page_settled: l.page_settled,
        page_changed,
        blocked: l.blocked,
    })
}

/// problems with the check itself that a reader must see next to the verdict
pub fn warnings(c: &Checked) -> Vec<String> {
    let mut w = Vec::new();
    if let Some(p) = &c.blocked {
        // settling and urls were never measured; one clear reason beats three vague ones
        w.push(p.clone());
        return w;
    }
    match c.page_settled {
        Some(true) => {}
        Some(false) => {
            w.push("page was still changing after 5s; verdicts describe a moving target".into())
        }
        None => w.push(
            "could not measure whether the page settled; see settle_error in the receipt".into(),
        ),
    }
    if c.page_changed {
        w.push("the tab moved to another url during the check (or its url could not be read); verdict set to unknown".into());
    }
    w
}

/// the overall verdict, downgraded to unknown when the tab moved to another
/// url while the facts were being checked: the answers would mix two pages
pub fn guard_navigation(
    verdict: Verdict,
    before: Option<&str>,
    after: Option<&str>,
) -> (Verdict, bool) {
    match (before, after) {
        (Some(b), Some(a)) if a == b => (verdict, false),
        // a different url, or one we could not read, means we cannot vouch for one page
        _ => (Verdict::Unknown, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_url_keeps_the_verdict() {
        assert_eq!(
            guard_navigation(Verdict::Yes, Some("a"), Some("a")),
            (Verdict::Yes, false)
        );
        assert_eq!(
            guard_navigation(Verdict::No, Some("a"), Some("a")),
            (Verdict::No, false)
        );
    }

    #[test]
    fn a_moved_tab_makes_any_verdict_unknown() {
        assert_eq!(
            guard_navigation(Verdict::Yes, Some("a"), Some("b")),
            (Verdict::Unknown, true)
        );
        assert_eq!(
            guard_navigation(Verdict::No, Some("a"), Some("b")),
            (Verdict::Unknown, true)
        );
    }

    #[test]
    fn an_unreadable_url_is_also_unknown() {
        assert_eq!(
            guard_navigation(Verdict::Yes, None, Some("a")),
            (Verdict::Unknown, true)
        );
        assert_eq!(
            guard_navigation(Verdict::Yes, Some("a"), None),
            (Verdict::Unknown, true)
        );
    }
}
