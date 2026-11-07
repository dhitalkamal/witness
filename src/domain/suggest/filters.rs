//! which page items make poor facts: volatile, self-changing, generic, or repeated.

use std::sync::LazyLock;

use regex::Regex;

use super::{AxItem, Check, Snapshot};

/// would this element or text fact also hold on the other snapshot
pub(super) fn shown_on(other: &Snapshot, check: &Check) -> bool {
    match check {
        // suggestions are plain role + name facts; snapshots hold no states
        Check::Element {
            role,
            name: Some(name),
            ..
        } => other
            .items
            .iter()
            .any(|i| &i.role == role && &i.name == name),
        Check::Text { text } => other.items.iter().any(|i| i.name.trim() == text),
        // url and field facts describe this page's own state; keep them
        _ => false,
    }
}

/// popularity counters and relative times: true now, different tomorrow
pub(super) fn changes_by_itself(s: &str) -> bool {
    static COUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^\s*(about\s+)?\d[\d.,]*\s*[km]?\s+(comments?|points?|languages?|views?|stars?|",
            r"forks?|likes?|repl(y|ies)|members?|results?|followers?|downloads?|votes?|answers?|",
            r"reviews?|watching|subscribers?|contributors?|commits?|releases?|tags?|branches)\b"
        ))
        .expect("valid regex")
    });
    static WHEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(\d+|an?|one)\s+(seconds?|minutes?|mins?|hours?|hrs?|days?|weeks?|months?|years?)\s+ago\b|\b(yesterday|just now)\b")
            .expect("valid regex")
    });
    COUNT.is_match(s) || WHEN.is_match(s)
}

/// a digit in a button or link name usually means a count or total ("Cart, 1 items")
pub(super) fn carries_state(it: &AxItem) -> bool {
    matches!(it.role.as_str(), "status" | "alert") || it.name.chars().any(|c| c.is_ascii_digit())
}

/// six or more digits in a row: order numbers, ids, timestamps, which differ every run
pub(super) fn volatile(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_digit())
        .any(|run| run.len() >= 6)
}

/// a text fact repeating an element's name adds nothing
pub(super) fn same_words(a: &Check, b: &Check) -> bool {
    let words = |c: &Check| match c {
        Check::Element { name, .. } => name.clone(),
        Check::Text { text } => Some(text.clone()),
        _ => None,
    };
    matches!((words(a), words(b)), (Some(x), Some(y)) if x == y)
}
