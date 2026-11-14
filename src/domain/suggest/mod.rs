//! proposing facts from what a page shows to assistive tech.
//!
//! input is an accessibility snapshot of the page after a step (and optionally
//! before it). output is a short list of facts a person can keep or drop.

use serde::{Deserialize, Serialize};

use super::fact::{Check, Fact};

mod filters;
use filters::{carries_state, changes_by_itself, same_words, shown_on, volatile};

/// roles that hold a user-entered value
pub const FIELD_ROLES: &[&str] = &["textbox", "searchbox", "combobox", "spinbutton"];
const STATE_ROLES: &[&str] = &["button", "link", "status", "alert"];
const MAX_SUGGESTIONS: usize = 12;
const MAX_TEXT: usize = 80;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxItem {
    pub role: String,
    pub name: String,
    #[serde(default)]
    pub value: String,
    /// inside the page's main landmark
    #[serde(default)]
    pub in_main: bool,
    /// inside a form control or button: its text is a typed value or a label,
    /// which the text check (rendered page text) cannot see
    #[serde(default)]
    pub in_control: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub url: String,
    pub items: Vec<AxItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub fact: Fact,
    pub why: String,
}

/// order: url, fields, state-carrying elements, main text. within each group,
/// what is new since `before` comes first. capped so a person can review it.
pub fn suggest(
    before: Option<&Snapshot>,
    after: &Snapshot,
    unlike: Option<&Snapshot>,
) -> Vec<Suggestion> {
    // a page with no main landmark at all: treat everything as content rather
    // than suggesting nothing
    let has_main = after.items.iter().any(|i| i.in_main);
    let content = |it: &AxItem| it.in_main || !has_main;
    let existed = |it: &AxItem| {
        before.is_some_and(|b| {
            b.items
                .iter()
                .any(|o| o.role == it.role && o.name == it.name && o.value == it.value)
        })
    };
    let usable = |it: &&AxItem| {
        !it.name.trim().is_empty()
            && !volatile(&it.name)
            && !volatile(&it.value)
            && !changes_by_itself(&it.name)
    };
    let mut out = vec![Suggestion {
        fact: fact(Check::Url {
            pattern: url_pattern(&after.url),
        }),
        why: "page url (query dropped, it changes between runs)".into(),
    }];

    // groups[kind][0] holds what is new since `before`, groups[kind][1] the rest
    let mut groups: Vec<[Vec<Suggestion>; 2]> =
        vec![Default::default(), Default::default(), Default::default()];
    for it in after.items.iter().filter(usable) {
        // without a before-snapshot nothing is known to be new, so nothing claims it
        let new = before.is_some() && !existed(it);
        let (group, check, why) = if FIELD_ROLES.contains(&it.role.as_str()) && !it.value.is_empty()
        {
            let why = if new {
                "field value changed in this step"
            } else {
                "field value"
            };
            (
                0,
                Check::Field {
                    name: it.name.clone(),
                    value: it.value.clone(),
                },
                why,
            )
        } else if (it.role == "heading" && content(it))
            || (STATE_ROLES.contains(&it.role.as_str()) && carries_state(it))
        {
            let why = if new {
                "appeared or changed in this step"
            } else {
                "names current state"
            };
            (1, Check::element(&it.role, &it.name), why)
        } else if it.role == "StaticText"
            && content(it)
            // suggest only what the text check can see: typed values and button
            // labels are not rendered page text (field facts cover typed values)
            && !it.in_control
            && it.name.chars().count() <= MAX_TEXT
        {
            let why = if new {
                "new text in the main area"
            } else {
                "text in the main area"
            };
            (
                2,
                Check::Text {
                    text: it.name.trim().to_string(),
                },
                why,
            )
        } else {
            continue;
        };
        groups[group][usize::from(!new)].push(Suggestion {
            fact: fact(check),
            why: why.into(),
        });
    }
    for s in groups
        .into_iter()
        .flat_map(|[new, old]| new.into_iter().chain(old))
    {
        let dup = out
            .iter()
            .any(|o| o.fact.check == s.fact.check || same_words(&o.fact.check, &s.fact.check));
        // also true on the other page: does not tell this page apart, drop it
        let generic = unlike.is_some_and(|other| shown_on(other, &s.fact.check));
        if !dup && !generic && out.len() < MAX_SUGGESTIONS {
            out.push(s);
        }
    }
    out
}

fn fact(check: Check) -> Fact {
    Fact {
        check,
        negate: false,
    }
}

/// whole-url regex: any scheme and host, this exact path, then any query or
/// fragment (those change between runs). anchored at both ends so a page with
/// the same tail under another path does not match.
fn url_pattern(url: &str) -> String {
    let path = url_path(url);
    // a bare host shows as "https://x" or "https://x/"; accept both
    let path = if path == "/" {
        "/?".to_string()
    } else {
        regex::escape(path)
    };
    // pinned to this host (any port); http and https both count as the same site
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    let scheme = if scheme.eq_ignore_ascii_case("file") {
        "file"
    } else {
        "https?"
    };
    format!(
        r"^{scheme}://{}(:\d+)?{path}([?#].*)?$",
        regex::escape(host)
    )
}

fn url_path(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    // the host ends at the first of / ? #, so "h?x=/y" has path "/"
    let start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let tail = &rest[start..];
    if !tail.starts_with('/') {
        return "/";
    }
    tail.split(['?', '#']).next().unwrap_or("/")
}

/// a toml basic string in plain ascii: anything else (a non-breaking space, an
/// accented letter, an icon glyph) is written as \uXXXX so nothing invisible or
/// lookalike hides in a facts file. the value it parses back to is unchanged.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ' '..='~' => out.push(c),
            c if (c as u32) <= 0xFFFF => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push_str(&format!("\\U{:08X}", c as u32)),
        }
    }
    out.push('"');
    out
}

/// suggestions as a facts file, one `# why` comment per fact
pub fn to_toml(suggestions: &[Suggestion]) -> String {
    let mut out =
        String::from("# suggested by witness: keep what must be true, delete the rest\n\n");
    for s in suggestions {
        let body = match &s.fact.check {
            Check::Url { pattern } => format!("url = {}", quoted(pattern)),
            Check::Text { text } => format!("text = {}", quoted(text)),
            Check::Field { name, value } => {
                format!("field = {}\nvalue = {}", quoted(name), quoted(value))
            }
            Check::Element {
                role,
                name,
                states,
                count,
            } => {
                let mut keys = vec![format!("role = {}", quoted(role))];
                keys.extend(name.iter().map(|n| format!("name = {}", quoted(n))));
                keys.extend(states.iter().map(|(s, on)| {
                    let s = serde_json::to_value(s).unwrap_or_default();
                    format!("{} = {on}", s.as_str().unwrap_or_default())
                }));
                keys.extend(count.iter().map(|c| format!("count = {c}")));
                format!("element = {{ {} }}", keys.join(", "))
            }
        };
        out.push_str(&format!("# {}\n[[fact]]\n{body}\n\n", s.why));
    }
    out
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_edges;
#[cfg(test)]
mod tests_quality;
