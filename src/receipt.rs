//! the receipt: a json record of one check run, enough to understand a
//! failure without re-running it. holds snippets and a dom hash, never the page.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::check::FactResult;
use crate::domain::Verdict;

#[derive(Debug, Serialize)]
pub struct Receipt {
    pub witness_version: &'static str,
    /// "launch": witness opened the page itself; "attach": read-only check of an existing tab
    pub mode: &'static str,
    /// "independent": facts written by someone other than the agent being checked;
    /// "self-written": the agent's own facts, which show intent, not proof
    pub facts_source: &'static str,
    /// the --url given; none in attach mode
    pub url_requested: Option<String>,
    pub url_final: Option<String>,
    pub dom_sha256: Option<String>,
    /// false: the page was still changing when checked, so verdicts may describe a moving target
    pub page_settled: Option<bool>,
    pub started_unix_ms: u128,
    pub finished_unix_ms: u128,
    pub verdict: Verdict,
    pub facts: Vec<FactResult>,
}

pub fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

impl Receipt {
    /// write under `dir` as <start ms>-<pid>.json and return the path
    pub fn write_to(&self, dir: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(format!(
            "{}-{}.json",
            self.started_unix_ms,
            std::process::id()
        ));
        std::fs::write(&path, serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }
}
