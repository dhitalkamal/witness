//! the check use case: evaluate facts against a page and collect evidence.
//!
//! talks to the browser only through the Page port, so the rules here are
//! tested with a fake page and the cdp module supplies the real one.

use anyhow::Result;
use regex::Regex;
use serde::Serialize;

use crate::domain::{Check, Fact, Verdict, overall, snippet};

pub mod element;

/// result of looking something up by accessible name.
#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    None,
    One(String),
    /// several matches; for fields this means we refuse to pick one
    Many(usize),
}

#[allow(async_fn_in_trait)]
pub trait Page {
    async fn url(&mut self) -> Result<String>;
    /// first visible element whose text contains `text`, as a snippet
    async fn find_text(&mut self, text: &str) -> Result<Option<String>>;
    /// current value of the form field with this accessible name
    async fn field_value(&mut self, name: &str) -> Result<Lookup>;
    /// elements with this role (and accessible name, when given), with their states
    async fn elements(&mut self, role: &str, name: Option<&str>) -> Result<Vec<element::Found>>;
}

#[derive(Debug, Clone, Serialize)]
pub struct FactResult {
    pub fact: Fact,
    pub verdict: Verdict,
    pub evidence: Option<String>,
    pub detail: Option<String>,
}

pub async fn run<P: Page>(page: &mut P, facts: &[Fact]) -> (Vec<FactResult>, Verdict) {
    let mut results = Vec::with_capacity(facts.len());
    for fact in facts {
        let (verdict, evidence, detail) = match evaluate(page, &fact.check).await {
            Ok((v, evidence, detail)) => (v.negated(fact.negate), evidence, detail),
            // a page error means we could not look, which is never a pass, even under `not`
            Err(e) => (Verdict::Unknown, None, Some(format!("{e:#}"))),
        };
        results.push(FactResult {
            fact: fact.clone(),
            verdict,
            evidence: evidence.map(|e| snippet(&e)),
            detail,
        });
    }
    let all = overall(&results.iter().map(|r| r.verdict).collect::<Vec<_>>());
    (results, all)
}

type Outcome = (Verdict, Option<String>, Option<String>);

/// verdict before the `not` flag, plus evidence and a human detail line
async fn evaluate<P: Page>(page: &mut P, check: &Check) -> Result<Outcome> {
    let yes_no = |b: bool| if b { Verdict::Yes } else { Verdict::No };
    Ok(match check {
        Check::Url { pattern } => {
            let url = page.url().await?;
            // pattern was validated when the facts file was parsed
            let hit = Regex::new(pattern)?.is_match(&url);
            (yes_no(hit), Some(url), None)
        }
        Check::Text { text } => match page.find_text(text).await? {
            Some(found) => (Verdict::Yes, Some(found), None),
            None => (
                Verdict::No,
                None,
                Some("text not visible on the page".into()),
            ),
        },
        Check::Field { name, value } => match page.field_value(name).await? {
            Lookup::One(actual) => {
                let detail = (actual != *value).then(|| format!("field holds {actual:?}"));
                (yes_no(actual == *value), Some(actual), detail)
            }
            Lookup::None => (Verdict::No, None, Some(format!("no field named {name:?}"))),
            Lookup::Many(n) => (
                Verdict::Unknown,
                None,
                Some(format!("{n} fields named {name:?}, refusing to pick one")),
            ),
        },
        Check::Element { role, name, .. } => {
            let found = page.elements(role, name.as_deref()).await?;
            element::judge(check, &found)
        }
    })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_element;
