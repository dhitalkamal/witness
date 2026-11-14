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
    /// why settling could not be measured, when it failed outright
    pub settle_error: Option<String>,
    /// the tab's url changed while facts were checked; the verdict is then unknown
    pub page_changed: bool,
    /// why nothing could be read or compared: a popup froze the tab, or a
    /// fresh load landed on another url. every fact is then unknown
    pub blocked: Option<String>,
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
        let stem = format!("{}-{}", self.started_unix_ms, std::process::id());
        write_new(dir, &stem, &serde_json::to_vec_pretty(self)?)
    }
}

/// write `body` as <stem>.json under `dir` without ever replacing a file: a name
/// that is taken gets .1.json, .2.json, ... so no receipt destroys another
pub fn write_new(dir: &Path, stem: &str, body: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for n in 0..1000 {
        let candidate = if n == 0 {
            dir.join(format!("{stem}.json"))
        } else {
            dir.join(format!("{stem}.{n}.json"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut f) => {
                std::io::Write::write_all(&mut f, body)
                    .with_context(|| format!("writing {}", candidate.display()))?;
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("creating {}", candidate.display())),
        }
    }
    anyhow::bail!(
        "could not find a free receipt name for {stem} in {}",
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(started: u128) -> Receipt {
        Receipt {
            witness_version: "test",
            mode: "launch",
            facts_source: "independent",
            url_requested: None,
            url_final: None,
            dom_sha256: None,
            page_settled: None,
            settle_error: None,
            page_changed: false,
            blocked: None,
            started_unix_ms: started,
            finished_unix_ms: started,
            verdict: Verdict::Yes,
            facts: vec![],
        }
    }

    #[test]
    fn receipts_started_in_the_same_millisecond_never_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let a = receipt(42).write_to(dir.path()).unwrap();
        let b = receipt(42).write_to(dir.path()).unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
