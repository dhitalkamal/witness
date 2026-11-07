//! replay: run a route in a throwaway chrome, checking facts after every step.
//!
//! stops at the first step that is not all yes. acts only on hosts the route
//! allows, only in a chrome witness started, and never writes a secret down.

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// how long a step waits for its facts unless it sets `wait`
const DEFAULT_WAIT: Duration = Duration::from_secs(10);
const RECHECK_EVERY: Duration = Duration::from_millis(250);

use anyhow::{Result, bail};
use serde::Serialize;

use crate::cdp::dialogs::DialogWatch;
use crate::cdp::target::Miss;
use crate::cdp::{Browser, CdpPage, LaunchOptions};
use crate::check::{self, FactResult, Page};
use crate::domain::route::{Action, Popup, Route, Step, host_allowed, host_of, judge, redact};
use crate::domain::{Fact, Verdict};
use crate::receipt::{now_ms, write_new};

#[derive(Debug, Clone, Default)]
pub struct ReplayOptions {
    pub chrome: Option<PathBuf>,
    pub verbose: bool,
    pub receipts: PathBuf,
    /// run in a visible window
    pub show: bool,
    /// pause this long before each action, with the target highlighted
    pub slow_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepOutcome {
    pub index: usize,
    /// what was done, with secrets replaced by ***
    pub action: String,
    pub verdict: Verdict,
    pub detail: Option<String>,
    pub facts: Vec<FactResult>,
    /// native popups that opened during the step, and how witness answered
    pub popups: Vec<Popup>,
}

#[derive(Debug, Clone)]
pub struct Replayed {
    pub steps: Vec<StepOutcome>,
    pub verdict: Verdict,
    pub receipt: PathBuf,
}

#[derive(Serialize)]
struct RouteReceipt<'a> {
    witness_version: &'static str,
    mode: &'static str,
    route: &'a str,
    start: &'a str,
    url_final: Option<String>,
    started_unix_ms: u128,
    finished_unix_ms: u128,
    verdict: Verdict,
    steps_total: usize,
    steps: &'a [StepOutcome],
}

/// Err only when witness cannot or must not run: chrome failed, or a guard refused
pub async fn replay(route: &Route, opts: &ReplayOptions) -> Result<Replayed> {
    let started = now_ms();
    let browser = Browser::launch(LaunchOptions {
        chrome: opts.chrome.clone(),
        verbose: opts.verbose,
        show: opts.show,
    })
    .await?;
    let ran = run_steps(&browser, route, opts.slow_ms).await;
    if opts.show {
        // leave the final page on screen for a moment before the window closes
        tokio::time::sleep(std::time::Duration::from_millis(
            (opts.slow_ms * 3).max(2000),
        ))
        .await;
    }
    browser.close().await;
    let (steps, url_final) = ran?;

    // all yes only when every step ran and passed; otherwise the stopping step decides
    let verdict = match steps.last() {
        Some(last) if steps.len() == route.steps.len() && last.verdict == Verdict::Yes => {
            Verdict::Yes
        }
        Some(last) => last.verdict,
        None => Verdict::Unknown,
    };
    let receipt = RouteReceipt {
        witness_version: env!("CARGO_PKG_VERSION"),
        mode: "replay",
        route: &route.name,
        start: &route.start,
        url_final,
        started_unix_ms: started,
        finished_unix_ms: now_ms(),
        verdict,
        steps_total: route.steps.len(),
        steps: &steps,
    };
    // redact the whole document: a secret can surface in any field (evidence, errors)
    let body = redact(&serde_json::to_string_pretty(&receipt)?, &route.secrets);
    let path = write_new(
        &opts.receipts,
        &format!("{started}-{}-replay", std::process::id()),
        body.as_bytes(),
    )?;
    Ok(Replayed {
        steps,
        verdict,
        receipt: path,
    })
}

async fn run_steps(
    browser: &Browser,
    route: &Route,
    slow_ms: u64,
) -> Result<(Vec<StepOutcome>, Option<String>)> {
    // open blank first so the popup watcher is listening before the start page
    // loads; a popup shown while loading counts against step 1
    let mut page = browser.open("about:blank", 0).await?;
    let popups = DialogWatch::start(&page);
    page.navigate(&route.start).await?;
    let mut out = Vec::new();
    for (i, step) in route.steps.iter().enumerate() {
        guard(&mut page, step, route).await?;
        let action = redact(&describe(step), &route.secrets);
        popups.expect(step.dialog.clone());
        let mut outcome = match page.act(step, slow_ms).await {
            Err(e) => {
                // a target that is gone fails the step; anything else means we could not tell
                let verdict = match e.downcast_ref::<Miss>() {
                    Some(Miss::None(_)) => Verdict::No,
                    _ => Verdict::Unknown,
                };
                let detail = Some(redact(&format!("{e:#}"), &route.secrets));
                StepOutcome {
                    index: i + 1,
                    action,
                    verdict,
                    detail,
                    facts: vec![],
                    popups: vec![],
                }
            }
            Ok(settled) => {
                let (facts, verdict) = if step.expect.is_empty() {
                    // nothing to check: the action itself succeeding is the step
                    (vec![], Verdict::Yes)
                } else {
                    // a popup already failed the step: look once, do not wait for facts
                    // that the dismissed popup has made impossible
                    let wait = match popups.went_wrong() {
                        true => Duration::ZERO,
                        false => step.wait.unwrap_or(DEFAULT_WAIT),
                    };
                    await_facts(&mut page, &step.expect, wait).await
                };
                let detail = (!settled).then(|| "page was still changing after 5s".to_string());
                StepOutcome {
                    index: i + 1,
                    action,
                    verdict,
                    detail,
                    facts,
                    popups: vec![],
                }
            }
        };
        // a popup that went other than declared fails the step whatever the facts say
        outcome.popups = popups.take();
        if let Some(why) = judge(step.dialog.as_ref(), &outcome.popups) {
            let why = redact(&why, &route.secrets);
            outcome.verdict = Verdict::No;
            outcome.detail = Some(match outcome.detail.take() {
                Some(d) => format!("{why}; {d}"),
                None => why,
            });
        }
        let stop = outcome.verdict != Verdict::Yes;
        out.push(outcome);
        if stop {
            break;
        }
    }
    Ok((out, page.url().await.ok()))
}

/// re-check a step's facts until they all hold or its wait runs out. a pass is
/// only accepted if it still holds once the page has gone quiet again, so a value
/// that was true for a moment (then replaced) does not count.
async fn await_facts(
    page: &mut CdpPage,
    expect: &[Fact],
    wait: Duration,
) -> (Vec<FactResult>, Verdict) {
    let deadline = Instant::now() + wait;
    loop {
        let (facts, verdict) = check::run(page, expect).await;
        if verdict == Verdict::Yes {
            // settle errors are fine here: the re-check below decides
            let _ = page.settle().await;
            let (again, confirmed) = check::run(page, expect).await;
            if confirmed == Verdict::Yes {
                return (again, confirmed);
            }
        }
        if Instant::now() >= deadline {
            return (facts, verdict);
        }
        tokio::time::sleep(RECHECK_EVERY).await;
    }
}

/// refuse to act unless both the current page and a goto destination are allowed
async fn guard(page: &mut CdpPage, step: &Step, route: &Route) -> Result<()> {
    let here = page.url().await?;
    if !host_allowed(&here, &route.allow_hosts) {
        bail!(
            "refusing to act: the page is on {}, which is not in allow_hosts",
            host_of(&here)
        );
    }
    if let Action::Goto { url } = &step.action
        && !host_allowed(url, &route.allow_hosts)
    {
        bail!(
            "refusing to open {}: its host is not in allow_hosts",
            host_of(url)
        );
    }
    Ok(())
}

fn describe(step: &Step) -> String {
    let target = step.target.as_ref().map(|t| {
        let near = t
            .near
            .as_ref()
            .map(|n| format!(" near {n:?}"))
            .unwrap_or_default();
        format!(" {} {:?}{near}", t.role, t.name)
    });
    let target = target.unwrap_or_default();
    match &step.action {
        Action::Goto { url } => format!("goto {url}"),
        Action::Click => format!("click{target}"),
        Action::Type { text } => format!("type{target}: {text:?}"),
        Action::Select { option } => format!("select{target}: {option:?}"),
        Action::Press { key } => format!("press {key}"),
    }
}
