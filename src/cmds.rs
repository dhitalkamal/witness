//! bodies of the run, snapshot and suggest commands; main.rs holds the cli shape.

use std::path::PathBuf;

use anyhow::{Context, Result};

use witness::cdp::Browser;
use witness::domain::route::{Inputs, parse_route, redact};
use witness::domain::suggest::{Snapshot, suggest, to_toml};
use witness::domain::{Verdict, exit_code};
use witness::replay::{ReplayOptions, replay};

use crate::RunArgs;

pub(crate) async fn cmd_run(a: RunArgs) -> Result<u8> {
    let src = std::fs::read_to_string(&a.route)
        .with_context(|| format!("reading {}", a.route.display()))?;
    let mut inputs = Inputs::default();
    for kv in &a.inputs {
        let (k, v) = kv.split_once('=').context("--input takes NAME=VALUE")?;
        inputs.plain.insert(k.to_string(), v.to_string());
    }
    for kv in &a.input_env {
        let (k, var) = kv.split_once('=').context("--input-env takes NAME=VAR")?;
        let v = std::env::var(var)
            .with_context(|| format!("environment variable {var} (for input {k}) is not set"))?;
        inputs.env.insert(k.to_string(), v);
    }
    let route = parse_route(&src, &inputs)?;
    let opts = ReplayOptions {
        chrome: a.chrome,
        verbose: a.verbose,
        receipts: a.receipts,
        show: a.show,
        // slow enough to follow by eye when shown, full speed otherwise
        slow_ms: a.slow_ms.unwrap_or(if a.show { 800 } else { 0 }),
    };
    let out = replay(&route, &opts).await?;

    // every printed line goes through redaction, like the receipt
    let say = |line: String| eprintln!("{}", redact(&line, &route.secrets));
    for s in &out.steps {
        let why = s
            .detail
            .as_deref()
            .map(|d| format!("  ({d})"))
            .unwrap_or_default();
        say(format!(
            "{:<7} step {}: {}{why}",
            s.verdict, s.index, s.action
        ));
        for f in s.facts.iter().filter(|f| f.verdict != Verdict::Yes) {
            let what = serde_json::to_string(&f.fact.check).unwrap_or_default();
            let fwhy = f
                .detail
                .as_deref()
                .map(|d| format!("  ({d})"))
                .unwrap_or_default();
            say(format!("        {} {what}{fwhy}", f.verdict));
        }
    }
    if out.steps.len() < route.steps.len() {
        say(format!(
            "stopped after step {} of {}",
            out.steps.len(),
            route.steps.len()
        ));
    }
    say(format!("{} -> {}", out.verdict, out.receipt.display()));
    Ok(exit_code(out.verdict) as u8)
}

pub(crate) async fn cmd_snapshot(cdp: &str, tab: Option<&str>, out: &PathBuf) -> Result<u8> {
    let snap = read_snapshot(cdp, tab).await?;
    // create_new: refuse to replace an existing file, snapshots hold page text
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .with_context(|| format!("{} already exists or cannot be created", out.display()))?;
    std::io::Write::write_all(&mut file, serde_json::to_string_pretty(&snap)?.as_bytes())?;
    eprintln!("snapshot of {} -> {}", snap.url, out.display());
    Ok(0)
}

pub(crate) async fn cmd_suggest(
    cdp: &str,
    tab: Option<&str>,
    since: Option<PathBuf>,
    unlike: Option<PathBuf>,
) -> Result<u8> {
    let before = since.as_deref().map(load_snapshot).transpose()?;
    let unlike = unlike.as_deref().map(load_snapshot).transpose()?;
    let after = read_snapshot(cdp, tab).await?;
    print!(
        "{}",
        to_toml(&suggest(before.as_ref(), &after, unlike.as_ref()))
    );
    Ok(0)
}

/// a snapshot file written by `witness snapshot`
fn load_snapshot(path: &std::path::Path) -> Result<Snapshot> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text)
        .with_context(|| format!("{} is not a witness snapshot", path.display()))
}

/// attach read-only, wait for the page to settle, read its accessibility tree
async fn read_snapshot(cdp: &str, tab: Option<&str>) -> Result<Snapshot> {
    let browser = Browser::attach(cdp, false).await?;
    let snap = async {
        let mut page = browser.inspect(tab).await?;
        page.settle().await?;
        page.snapshot().await
    }
    .await;
    browser.close().await;
    snap
}
