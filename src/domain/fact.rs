//! facts: statements about a page that are true or false right now.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Check {
    Url { pattern: String },
    Text { text: String },
    Field { name: String, value: String },
    Element { role: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fact {
    #[serde(flatten)]
    pub check: Check,
    pub negate: bool,
}

// file shape: a list of [[fact]] tables, each naming exactly one kind
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    fact: Vec<RawFact>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFact {
    url: Option<String>,
    text: Option<String>,
    field: Option<String>,
    value: Option<String>,
    element: Option<RawElement>,
    #[serde(default)]
    not: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawElement {
    role: String,
    name: String,
}

pub fn parse_facts(src: &str) -> Result<Vec<Fact>> {
    let file: File = toml::from_str(src).context("facts file is not valid")?;
    if file.fact.is_empty() {
        bail!("facts file has no [[fact]] entries");
    }
    file.fact
        .into_iter()
        .enumerate()
        // one flat message so the user sees which fact and why: "fact 2: url is not a valid regex: ..."
        .map(|(i, raw)| to_fact(raw).map_err(|e| anyhow::anyhow!("fact {}: {e:#}", i + 1)))
        .collect()
}

/// one fact from an already-parsed toml table, e.g. a route step's expect list
pub fn fact_from_toml(v: toml::Value) -> Result<Fact> {
    let raw: RawFact = v.try_into().context("not a fact")?;
    to_fact(raw)
}

fn to_fact(raw: RawFact) -> Result<Fact> {
    let kinds = [
        raw.url.is_some(),
        raw.text.is_some(),
        raw.field.is_some(),
        raw.element.is_some(),
    ];
    if kinds.iter().filter(|k| **k).count() != 1 {
        bail!("expected exactly one of url, text, field, element");
    }
    if raw.value.is_some() && raw.field.is_none() {
        bail!("value only goes with field");
    }
    // an empty text or url matches every page, an empty name matches nothing sensible;
    // field `value` may be empty on purpose ("this field is blank")
    let blank = |s: &Option<String>| s.as_deref().is_some_and(|v| v.trim().is_empty());
    let el_blank = raw
        .element
        .as_ref()
        .is_some_and(|e| e.role.trim().is_empty() || e.name.trim().is_empty());
    if blank(&raw.url) || blank(&raw.text) || blank(&raw.field) || el_blank {
        bail!("empty url, text, field or element name would match anything; give a real value");
    }
    let check = if let Some(pattern) = raw.url {
        regex::Regex::new(&pattern).context("url is not a valid regex")?;
        Check::Url { pattern }
    } else if let Some(text) = raw.text {
        Check::Text { text }
    } else if let Some(name) = raw.field {
        let value = raw.value.context("field needs a value")?;
        Check::Field { name, value }
    } else {
        let el = raw.element.expect("one kind is set");
        Check::Element {
            role: el.role,
            name: el.name,
        }
    };
    Ok(Fact {
        check,
        negate: raw.not,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Fact {
        let mut facts = parse_facts(src).expect("parses");
        assert_eq!(facts.len(), 1);
        facts.remove(0)
    }

    #[test]
    fn parses_each_kind() {
        let src = r##"
            [[fact]]
            url = "/profile$"
            [[fact]]
            text = "Saved"
            [[fact]]
            field = "Name"
            value = "Kamal"
            [[fact]]
            element = { role = "listitem", name = "#1 Kamal" }
        "##;
        let facts = parse_facts(src).unwrap();
        let checks: Vec<_> = facts.iter().map(|f| f.check.clone()).collect();
        assert_eq!(
            checks,
            vec![
                Check::Url {
                    pattern: "/profile$".into()
                },
                Check::Text {
                    text: "Saved".into()
                },
                Check::Field {
                    name: "Name".into(),
                    value: "Kamal".into()
                },
                Check::Element {
                    role: "listitem".into(),
                    name: "#1 Kamal".into()
                },
            ]
        );
        assert!(facts.iter().all(|f| !f.negate));
    }

    #[test]
    fn not_flag_negates() {
        let f = one("[[fact]]\ntext = \"Error\"\nnot = true\n");
        assert!(f.negate);
    }

    #[test]
    fn rejects_fact_with_two_kinds() {
        let err = parse_facts("[[fact]]\ntext = \"a\"\nurl = \"b\"\n").unwrap_err();
        assert!(err.to_string().contains("fact 1"), "{err}");
    }

    #[test]
    fn rejects_field_without_value() {
        let err = parse_facts("[[fact]]\nfield = \"Name\"\n").unwrap_err();
        assert!(err.to_string().contains("value"), "{err}");
    }

    #[test]
    fn rejects_bad_url_regex() {
        let err = parse_facts("[[fact]]\nurl = \"(\"\n").unwrap_err();
        assert!(err.to_string().contains("regex"), "{err}");
    }

    #[test]
    fn rejects_empty_values_that_would_match_anything() {
        // text = "" is contained in every page, url = "" matches every url
        for src in [
            "[[fact]]\ntext = \"\"\n",
            "[[fact]]\ntext = \"   \"\n",
            "[[fact]]\nurl = \"\"\n",
            "[[fact]]\nfield = \"\"\nvalue = \"x\"\n",
            "[[fact]]\nelement = { role = \"button\", name = \"\" }\n",
            "[[fact]]\nelement = { role = \"\", name = \"Save\" }\n",
        ] {
            let err = parse_facts(src).unwrap_err().to_string();
            assert!(err.contains("empty"), "{src:?}: {err}");
        }
        // an empty field value is a real expectation: "this field is blank"
        assert!(parse_facts("[[fact]]\nfield = \"Note\"\nvalue = \"\"\n").is_ok());
    }

    #[test]
    fn rejects_empty_and_unknown_keys() {
        assert!(parse_facts("").is_err());
        assert!(parse_facts("[[fact]]\ntxt = \"typo\"\n").is_err());
    }
}
