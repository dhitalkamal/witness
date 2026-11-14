//! the check tool: attach to the agent's chrome, check facts, return verdicts.
//!
//! a "no" verdict is a normal result. isError means the check could not run,
//! with a message the agent can act on.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::protocol::Tools;
use crate::cdp::Browser;
use crate::domain::{Fact, parse_facts};
use crate::fresh::{FreshFrom, open_fresh};
use crate::receipt::now_ms;
use crate::run::{self, INDEPENDENT, Run, SELF_WRITTEN};

pub struct CheckTool {
    /// fixed by whoever starts the server; tool calls cannot choose where files go
    pub receipts: PathBuf,
    pub verbose: bool,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "cdp": { "type": "string", "description": "your chrome's debugging address on this machine, e.g. http://127.0.0.1:9222" },
            "tab": { "type": "string", "description": "part of the url of the tab to check; needed when several tabs are open" },
            "fresh": { "type": "boolean", "description": "true: witness reopens the tab's url in its own browser (with your cookies for that url) and checks there, so it sees what the server stored, not what your tab merely shows (optimistic updates). use it to confirm saves; pages behind localStorage logins or reached by a form post may land elsewhere and read unknown" },
            "facts_file": { "type": "string", "description": "path to a .toml facts file written for this task (independent evidence)" },
            "facts": { "type": "string", "description": "inline toml [[fact]] entries you wrote yourself (self-written, shows intent only). each [[fact]] has one of: url = \"regex\"; text = \"visible text\"; field = \"label\" with value = \"...\"; element = { role = \"button\", name = \"Pay\" } with optional checked, selected, disabled, expanded (true or false) and count = n (exact; name optional with count). add not = true to require the opposite." }
        },
        "required": ["cdp"]
    })
}

/// facts and their source label from the tool arguments
fn load_facts(args: &Value) -> Result<(Vec<Fact>, &'static str, String)> {
    match (args["facts_file"].as_str(), args["facts"].as_str()) {
        (Some(_), Some(_)) => bail!("give facts_file or facts, not both"),
        (None, None) => bail!("give facts_file (a .toml path) or facts (inline toml)"),
        (None, Some(inline)) => Ok((parse_facts(inline)?, SELF_WRITTEN, "inline facts".into())),
        (Some(path), None) => {
            let path = Path::new(path);
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                bail!("facts_file must be a .toml file");
            }
            let src = std::fs::read_to_string(path)
                .with_context(|| format!("could not read facts_file {}", path.display()))?;
            // never pass parse details back: they quote lines of the file
            let facts = parse_facts(&src).map_err(|_| {
                anyhow::anyhow!(
                    "facts_file {} is not a valid facts file (details withheld so file contents never leak; run `witness check` on it locally to see why)",
                    path.display()
                )
            })?;
            Ok((facts, INDEPENDENT, format!("facts from {}", path.display())))
        }
    }
}

impl CheckTool {
    async fn check(&self, args: &Value) -> Result<Value> {
        let addr = args["cdp"]
            .as_str()
            .context("cdp is required: your chrome's debugging address")?;
        let (facts, source, origin) = load_facts(args)?;
        let started = now_ms();
        let fresh = args["fresh"].as_bool().unwrap_or(false);
        let (browser, opened, mode, url_requested) = if fresh {
            let (b, p, tab_url) = open_fresh(FreshFrom {
                cdp: addr,
                tab: args["tab"].as_str(),
                chrome: None,
                verbose: self.verbose,
                settle_ms: 500,
            })
            .await?;
            (b, p, "fresh", Some(tab_url))
        } else {
            let b = Browser::attach(addr, self.verbose).await?;
            let p = b.inspect(args["tab"].as_str()).await;
            (b, p, "attach", None)
        };
        let run = Run {
            mode,
            url_requested,
            facts: &facts,
            facts_source: source,
            receipts: &self.receipts,
            started_unix_ms: started,
        };
        let checked = run::finish(browser, opened, run).await?;

        let verdict = checked.verdict.to_string();
        let mut text = format!("verdict: {verdict} ({source}: {origin})\n");
        for r in &checked.results {
            let not = if r.fact.negate { "not " } else { "" };
            let what = serde_json::to_string(&r.fact.check).unwrap_or_default();
            let why = r
                .detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default();
            // lowercase the verdict word only; fact values keep their case
            let v = r.verdict;
            text.push_str(&format!("{v} {not}{what}{why}\n"));
        }
        for w in run::warnings(&checked) {
            text.push_str(&format!("warning: {w}\n"));
        }
        text.push_str(&format!("receipt: {}", checked.receipt.display()));
        Ok(json!({
            "resultType": "complete",
            "content": [{ "type": "text", "text": text }],
            "structuredContent": {
                "verdict": checked.verdict,
                "facts_source": source,
                "facts": checked.results,
                "receipt": checked.receipt,
                "page_settled": checked.page_settled,
                "page_changed": checked.page_changed,
            },
            "isError": false,
        }))
    }
}

impl Tools for CheckTool {
    fn list(&self) -> Value {
        json!([{
            "name": "check",
            "title": "Check facts on a browser tab",
            "description": "Read-only check of a tab in your running chrome against facts. Returns yes/no/unknown per fact with evidence and writes a receipt. Use after each step of a task.",
            "inputSchema": schema(),
        }])
    }

    async fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
        if name != "check" {
            return Err(format!("unknown tool: {name}"));
        }
        Ok(self.check(args).await.unwrap_or_else(|e| {
            json!({
                "resultType": "complete",
                "content": [{ "type": "text", "text": format!("witness could not run the check: {e:#}") }],
                "isError": true,
            })
        }))
    }
}
