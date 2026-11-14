//! check rules against a fake page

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
    async fn elements(&mut self, role: &str, name: Option<&str>) -> Result<Vec<element::Found>> {
        Ok(self
            .elements
            .iter()
            .filter(|(r, nm)| r == role && name.is_none_or(|n| n == nm))
            .map(|(_, nm)| element::Found {
                name: nm.clone(),
                states: Default::default(),
            })
            .collect())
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
