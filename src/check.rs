//! the check use case: evaluate facts against a page and collect evidence.
//!
//! talks to the browser only through the Page port, so the rules here are
//! tested with a fake page and the cdp module supplies the real one.

use anyhow::Result;
use regex::Regex;
use serde::Serialize;

use crate::domain::{Check, Fact, Verdict, overall, snippet};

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
    /// elements with this role and accessible name; One/Many carry a description
    async fn element(&mut self, role: &str, name: &str) -> Result<Lookup>;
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
        Check::Element { role, name } => match page.element(role, name).await? {
            Lookup::One(desc) => (Verdict::Yes, Some(desc), None),
            Lookup::Many(n) => (Verdict::Yes, Some(format!("{n} matches")), None),
            Lookup::None => (Verdict::No, None, Some(format!("no {role} named {name:?}"))),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::parse_facts;
    use anyhow::bail;

    #[derive(Default)]
    struct FakePage {
        url: String,
        texts: Vec<String>,
        fields: Vec<(String, String)>,
        elements: Vec<(String, String)>,
        broken: bool,
    }

    impl Page for FakePage {
        async fn url(&mut self) -> Result<String> {
            if self.broken {
                bail!("page crashed")
            }
            Ok(self.url.clone())
        }
        async fn find_text(&mut self, text: &str) -> Result<Option<String>> {
            Ok(self.texts.iter().find(|t| t.contains(text)).cloned())
        }
        async fn field_value(&mut self, name: &str) -> Result<Lookup> {
            let hits: Vec<_> = self.fields.iter().filter(|(n, _)| n == name).collect();
            Ok(match hits.len() {
                0 => Lookup::None,
                1 => Lookup::One(hits[0].1.clone()),
                n => Lookup::Many(n),
            })
        }
        async fn element(&mut self, role: &str, name: &str) -> Result<Lookup> {
            let n = self
                .elements
                .iter()
                .filter(|(r, nm)| r == role && nm == name)
                .count();
            Ok(match n {
                0 => Lookup::None,
                1 => Lookup::One(format!("{role} \"{name}\"")),
                n => Lookup::Many(n),
            })
        }
    }

    fn page() -> FakePage {
        FakePage {
            url: "file:///demo.html?name=Kamal".into(),
            texts: vec!["Saved".into(), "#1 Kamal".into()],
            fields: vec![("Name".into(), "Kamal".into())],
            elements: vec![("listitem".into(), "#1 Kamal".into())],
            broken: false,
        }
    }

    async fn verdicts(p: &mut FakePage, src: &str) -> Vec<Verdict> {
        let facts = parse_facts(src).unwrap();
        run(p, &facts).await.0.iter().map(|r| r.verdict).collect()
    }

    #[tokio::test]
    async fn all_kinds_pass_on_a_matching_page() {
        let src = r##"
            [[fact]]
            url = "demo\\.html"
            [[fact]]
            text = "Saved"
            [[fact]]
            field = "Name"
            value = "Kamal"
            [[fact]]
            element = { role = "listitem", name = "#1 Kamal" }
        "##;
        let facts = parse_facts(src).unwrap();
        let (results, all) = run(&mut page(), &facts).await;
        assert!(
            results.iter().all(|r| r.verdict == Verdict::Yes),
            "{results:#?}"
        );
        assert_eq!(all, Verdict::Yes);
        assert_eq!(results[1].evidence.as_deref(), Some("Saved"));
    }

    #[tokio::test]
    async fn wrong_values_are_no() {
        let src = r##"
            [[fact]]
            url = "profile"
            [[fact]]
            text = "Error"
            [[fact]]
            field = "Name"
            value = "Bob"
            [[fact]]
            element = { role = "listitem", name = "#2 Kamal" }
        "##;
        assert_eq!(verdicts(&mut page(), src).await, vec![Verdict::No; 4]);
    }

    #[tokio::test]
    async fn missing_field_is_no_and_duplicate_field_is_unknown() {
        let mut p = page();
        assert_eq!(
            verdicts(&mut p, "[[fact]]\nfield = \"Email\"\nvalue = \"x\"\n").await,
            vec![Verdict::No]
        );
        p.fields.push(("Name".into(), "Bob".into()));
        assert_eq!(
            verdicts(&mut p, "[[fact]]\nfield = \"Name\"\nvalue = \"Kamal\"\n").await,
            vec![Verdict::Unknown]
        );
    }

    #[tokio::test]
    async fn not_flag_inverts() {
        assert_eq!(
            verdicts(&mut page(), "[[fact]]\ntext = \"Error\"\nnot = true\n").await,
            vec![Verdict::Yes]
        );
    }

    #[tokio::test]
    async fn page_errors_are_unknown_never_a_pass() {
        let mut p = FakePage {
            broken: true,
            ..page()
        };
        let facts = parse_facts("[[fact]]\nurl = \"x\"\nnot = true\n").unwrap();
        let (results, all) = run(&mut p, &facts).await;
        assert_eq!(results[0].verdict, Verdict::Unknown);
        assert!(
            results[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("page crashed")
        );
        assert_eq!(all, Verdict::Unknown);
    }

    #[tokio::test]
    async fn evidence_is_capped() {
        let mut p = FakePage {
            texts: vec!["Saved ".repeat(100)],
            ..page()
        };
        let facts = parse_facts("[[fact]]\ntext = \"Saved\"\n").unwrap();
        let ev = run(&mut p, &facts).await.0[0].evidence.clone().unwrap();
        assert!(ev.chars().count() <= 203);
    }
}
