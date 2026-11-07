//! suggestion quality on shapes seen on real sites (2026-11-07 verification):
//! facts must pin this page, on this host, and stay true tomorrow.

use super::tests::item;
use super::*;
use crate::domain::Check;

fn checks(s: &[Suggestion]) -> Vec<Check> {
    s.iter().map(|x| x.fact.check.clone()).collect()
}

fn url_re(s: &[Suggestion]) -> regex::Regex {
    let Check::Url { pattern } = &s[0].fact.check else {
        panic!("url first")
    };
    regex::Regex::new(pattern).unwrap()
}

#[test]
fn url_facts_are_pinned_to_the_host() {
    let snap = Snapshot {
        url: "https://www.saucedemo.com/cart.html?x=1".into(),
        items: vec![],
    };
    let re = url_re(&suggest(None, &snap, None));
    assert!(re.is_match("https://www.saucedemo.com/cart.html"));
    assert!(re.is_match("https://www.saucedemo.com/cart.html?y=2#top"));
    assert!(
        !re.is_match("https://evil.test/cart.html"),
        "same path, other host"
    );
    assert!(!re.is_match("https://www.saucedemo.com.evil.test/cart.html"));
    let root = Snapshot {
        url: "https://news.ycombinator.com/".into(),
        items: vec![],
    };
    let re = url_re(&suggest(None, &root, None));
    assert!(re.is_match("https://news.ycombinator.com/?p=2"));
    assert!(
        !re.is_match("https://example.com/"),
        "hn's '/' used to match every site"
    );
    let file = Snapshot {
        url: "file:///Users/x/shop.html".into(),
        items: vec![],
    };
    assert!(url_re(&suggest(None, &file, None)).is_match("file:///Users/x/shop.html?name=1"));
}

#[test]
fn popularity_counts_and_relative_times_are_not_facts() {
    let snap = Snapshot {
        url: "https://news.example/".into(),
        items: vec![
            item("link", "89\u{a0}comments", "", true),
            item("StaticText", "1,895 comments", "", true),
            item("StaticText", "60 languages", "", true),
            item("StaticText", "54.1k stars", "", true),
            item("StaticText", "3 hours ago", "", true),
            item("StaticText", "posted yesterday", "", true),
            // state that matters stays
            item("button", "Cart, 1 items", "", false),
            item("StaticText", "$29.99", "", true),
            item("StaticText", "Total: $32.39", "", true),
        ],
    };
    let c = checks(&suggest(None, &snap, None));
    for gone in [
        "89\u{a0}comments",
        "1,895 comments",
        "60 languages",
        "54.1k stars",
        "3 hours ago",
        "posted yesterday",
    ] {
        assert!(
            !c.iter()
                .any(|x| format!("{x:?}").contains(&format!("{gone:?}")[1..gone.len()])),
            "{gone} kept: {c:?}"
        );
    }
    assert!(c.contains(&Check::Element {
        role: "button".into(),
        name: "Cart, 1 items".into()
    }));
    assert!(c.contains(&Check::Text {
        text: "$29.99".into()
    }));
    assert!(c.contains(&Check::Text {
        text: "Total: $32.39".into()
    }));
}

#[test]
fn headings_outside_main_are_site_chrome() {
    let snap = Snapshot {
        url: "https://github.com/a/b".into(),
        items: vec![
            item("heading", "Navigation Menu", "", false),
            item("heading", "Footer", "", false),
            item("heading", "ripgrep", "", true),
        ],
    };
    let c = checks(&suggest(None, &snap, None));
    assert!(c.contains(&Check::Element {
        role: "heading".into(),
        name: "ripgrep".into()
    }));
    assert!(!c.contains(&Check::Element {
        role: "heading".into(),
        name: "Navigation Menu".into()
    }));
}

#[test]
fn pages_without_a_main_area_still_get_suggestions() {
    // no landmark at all: everything counts, rather than suggesting nothing
    let snap = Snapshot {
        url: "https://old.example/page".into(),
        items: vec![
            item("heading", "Results", "", false),
            item("StaticText", "Order 42 placed", "", false),
        ],
    };
    let c = checks(&suggest(None, &snap, None));
    assert!(
        c.contains(&Check::Element {
            role: "heading".into(),
            name: "Results".into()
        }),
        "{c:?}"
    );
    assert!(
        c.contains(&Check::Text {
            text: "Order 42 placed".into()
        }),
        "{c:?}"
    );
}

#[test]
fn unlike_drops_what_another_page_of_the_site_also_shows() {
    let regex_page = Snapshot {
        url: "https://docs.rs/regex/".into(),
        items: vec![
            item("heading", "Modules", "", true),
            item("heading", "Crate regex", "", true),
            item("StaticText", "Structs", "", true),
            item(
                "StaticText",
                "An implementation of regular expressions",
                "",
                true,
            ),
        ],
    };
    let serde_page = Snapshot {
        url: "https://docs.rs/serde/".into(),
        items: vec![
            item("heading", "Modules", "", true),
            item("StaticText", "Structs", "", true),
        ],
    };
    let c = checks(&suggest(None, &regex_page, Some(&serde_page)));
    assert!(!c.contains(&Check::Element {
        role: "heading".into(),
        name: "Modules".into()
    }));
    assert!(!c.contains(&Check::Text {
        text: "Structs".into()
    }));
    assert!(c.contains(&Check::Element {
        role: "heading".into(),
        name: "Crate regex".into()
    }));
    assert!(c.contains(&Check::Text {
        text: "An implementation of regular expressions".into()
    }));
}
