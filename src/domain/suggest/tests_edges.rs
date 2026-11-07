//! edge cases for suggestions: url anchoring, ordering, limits, reasons

use super::tests::{cart, checks, inventory, item};
use super::*;
use crate::domain::Check;

#[test]
fn url_fact_is_anchored_to_the_whole_url() {
    let s = suggest(None, &cart(), None);
    let Check::Url { pattern } = &s[0].fact.check else {
        panic!("url first")
    };
    let re = regex::Regex::new(pattern).unwrap();
    // same tail under another path is a different page
    assert!(!re.is_match("https://shop.test/old/cart.html"), "{pattern}");
    let root = Snapshot {
        url: "https://shop.test?tab=1".into(),
        items: vec![],
    };
    let s = suggest(None, &root, None);
    let Check::Url { pattern } = &s[0].fact.check else {
        panic!("url first")
    };
    let re = regex::Regex::new(pattern).unwrap();
    assert!(re.is_match("https://shop.test/?tab=2"), "{pattern}");
    assert!(!re.is_match("https://shop.test/cart.html"), "{pattern}");
}

#[test]
fn without_since_nothing_claims_to_have_changed() {
    let mut snap = inventory();
    snap.items[1].value = "Price (low to high)".into();
    for s in suggest(None, &snap, None) {
        assert!(
            !s.why.contains("changed") && !s.why.contains("new") && !s.why.contains("appeared"),
            "{}",
            s.why
        );
    }
}

#[test]
fn new_items_come_before_old_ones_for_elements_and_text() {
    let before = Snapshot {
        url: "https://shop.test/a".into(),
        items: vec![
            item("heading", "Old heading", "", true),
            item("StaticText", "Old text", "", true),
        ],
    };
    let mut after = before.clone();
    after.items.push(item("heading", "New heading", "", true));
    after.items.push(item("StaticText", "New text", "", true));
    let c = checks(&suggest(Some(&before), &after, None));
    let pos = |c2: Check| c.iter().position(|x| *x == c2).unwrap();
    assert!(
        pos(Check::Element {
            role: "heading".into(),
            name: "New heading".into()
        }) < pos(Check::Element {
            role: "heading".into(),
            name: "Old heading".into()
        })
    );
    assert!(
        pos(Check::Text {
            text: "New text".into()
        }) < pos(Check::Text {
            text: "Old text".into()
        })
    );
}

#[test]
fn volatile_and_long_text_limits() {
    let snap = Snapshot {
        url: "https://x.test/a".into(),
        items: vec![
            item("StaticText", "Ref 12345", "", true),
            item("StaticText", "Ref 123456", "", true),
            item("StaticText", &"x".repeat(80), "", true),
            item("StaticText", &"y".repeat(81), "", true),
            item("status", "Saved", "", false),
        ],
    };
    let c = checks(&suggest(None, &snap, None));
    assert!(
        c.contains(&Check::Text {
            text: "Ref 12345".into()
        }),
        "5 digits is fine: {c:?}"
    );
    assert!(
        !c.contains(&Check::Text {
            text: "Ref 123456".into()
        }),
        "6 digits is volatile"
    );
    assert!(c.contains(&Check::Text {
        text: "x".repeat(80)
    }));
    assert!(!c.contains(&Check::Text {
        text: "y".repeat(81)
    }));
    // status messages carry state even without a digit
    assert!(c.contains(&Check::Element {
        role: "status".into(),
        name: "Saved".into()
    }));
}

#[test]
fn every_suggested_fact_carries_its_reason_right_above_it() {
    let toml = to_toml(&suggest(Some(&inventory()), &cart(), None));
    let lines: Vec<&str> = toml.lines().collect();
    for (i, _) in lines.iter().enumerate().filter(|(_, l)| **l == "[[fact]]") {
        assert!(
            lines[i - 1].starts_with("# ") && lines[i - 1].len() > 3,
            "fact at line {i} has no reason"
        );
    }
}

#[test]
fn invisible_and_non_ascii_characters_are_written_as_escapes() {
    let snap = Snapshot {
        url: "https://x.test/a".into(),
        items: vec![
            item("StaticText", "Ships\u{a0}today", "", true),
            item("StaticText", "caf\u{e9}", "", true),
        ],
    };
    let toml = to_toml(&suggest(None, &snap, None));
    assert!(toml.is_ascii(), "{toml}");
    assert!(toml.contains("Ships\\u00A0today"), "{toml}");
    // the escape is only spelling: the fact still means the exact original text
    let parsed = crate::domain::parse_facts(&toml).unwrap();
    assert!(parsed.iter().any(|f| f.check
        == Check::Text {
            text: "Ships\u{a0}today".into()
        }));
    assert!(parsed.iter().any(|f| f.check
        == Check::Text {
            text: "caf\u{e9}".into()
        }));
}
