//! unit tests for fact suggestions

use super::*;
use crate::domain::{Check, parse_facts};

pub(super) fn item(role: &str, name: &str, value: &str, in_main: bool) -> AxItem {
    AxItem {
        role: role.into(),
        name: name.into(),
        value: value.into(),
        in_main,
        in_control: false,
    }
}

#[test]
fn text_inside_controls_is_never_suggested_as_text() {
    // what a filled checkout form looks like: the typed value and an
    // <input type=submit> label show up as StaticText inside their controls
    let mut typed = item("StaticText", "Dhital", "", true);
    typed.in_control = true;
    let mut label = item("StaticText", "Continue", "", true);
    label.in_control = true;
    let snap = Snapshot {
        url: "https://shop.test/form.html".into(),
        items: vec![item("textbox", "Last Name", "Dhital", true), typed, label],
    };
    let c = checks(&suggest(None, &snap, None));
    assert!(c.contains(&Check::Field {
        name: "Last Name".into(),
        value: "Dhital".into()
    }));
    assert!(
        !c.contains(&Check::Text {
            text: "Dhital".into()
        }),
        "{c:?}"
    );
    assert!(
        !c.contains(&Check::Text {
            text: "Continue".into()
        }),
        "{c:?}"
    );
}

pub(super) fn checks(s: &[Suggestion]) -> Vec<Check> {
    s.iter().map(|x| x.fact.check.clone()).collect()
}

pub(super) fn inventory() -> Snapshot {
    Snapshot {
        url: "https://shop.test/inventory.html".into(),
        items: vec![
            item("button", "Cart", "", false),
            item("combobox", "Sort products", "Name (A to Z)", false),
            item("StaticText", "Sauce Labs Backpack", "", true),
            item("StaticText", "$29.99", "", true),
        ],
    }
}

pub(super) fn cart() -> Snapshot {
    Snapshot {
        url: "https://shop.test/cart.html?session=abc".into(),
        items: vec![
            item("button", "Cart, 1 items", "", false),
            item("heading", "Your Cart", "", true),
            item("StaticText", "Your Cart", "", true),
            item("StaticText", "Sauce Labs Backpack", "", true),
            item("StaticText", "$29.99", "", true),
            item("button", "Remove", "", true),
            item(
                "StaticText",
                "Order 1234567 placed 2026-11-07T10:00:00",
                "",
                true,
            ),
            item("StaticText", "Menu", "", false),
        ],
    }
}

#[test]
fn url_fact_uses_the_path_without_query_and_anchors_it() {
    let s = suggest(None, &cart(), None);
    let Check::Url { pattern } = &s[0].fact.check else {
        panic!("first suggestion is the url")
    };
    let re = regex::Regex::new(pattern).unwrap();
    // the page it came from, with a query that changes between runs
    assert!(
        re.is_match("https://shop.test/cart.html?session=abc"),
        "{pattern}"
    );
    assert!(re.is_match("https://shop.test/cart.html"), "{pattern}");
    assert!(re.is_match("https://shop.test/cart.html#top"), "{pattern}");
    // but not a different page that merely starts the same way
    assert!(!re.is_match("https://shop.test/cart.html.bak"), "{pattern}");
    assert!(!re.is_match("https://shop.test/cart.htmlx"), "{pattern}");
}

#[test]
fn state_carrying_names_headings_and_main_text_are_suggested() {
    let c = checks(&suggest(Some(&inventory()), &cart(), None));
    assert!(
        c.contains(&Check::Element {
            role: "button".into(),
            name: "Cart, 1 items".into()
        }),
        "{c:?}"
    );
    assert!(
        c.contains(&Check::Element {
            role: "heading".into(),
            name: "Your Cart".into()
        }),
        "{c:?}"
    );
    assert!(
        c.contains(&Check::Text {
            text: "Sauce Labs Backpack".into()
        }),
        "{c:?}"
    );
    assert!(
        c.contains(&Check::Text {
            text: "$29.99".into()
        }),
        "{c:?}"
    );
}

#[test]
fn noise_is_left_out() {
    let c = checks(&suggest(Some(&inventory()), &cart(), None));
    // a plain button label carries no state; text outside main is chrome
    assert!(!c.contains(&Check::Element {
        role: "button".into(),
        name: "Remove".into()
    }));
    assert!(!c.contains(&Check::Text {
        text: "Menu".into()
    }));
    // order numbers and timestamps differ every run
    assert!(
        c.iter().all(|x| !format!("{x:?}").contains("1234567")),
        "{c:?}"
    );
    // a heading's text is not suggested twice
    assert!(
        !c.contains(&Check::Text {
            text: "Your Cart".into()
        }),
        "{c:?}"
    );
}

#[test]
fn changed_field_values_are_suggested_first_after_the_url() {
    let mut after = inventory();
    after.items[1].value = "Price (low to high)".into();
    let s = suggest(Some(&inventory()), &after, None);
    assert_eq!(
        s[1].fact.check,
        Check::Field {
            name: "Sort products".into(),
            value: "Price (low to high)".into()
        }
    );
    assert!(s[1].why.contains("changed"), "{}", s[1].why);
}

#[test]
fn empty_fields_are_not_suggested() {
    let snap = Snapshot {
        url: "https://x.test/a".into(),
        items: vec![item("textbox", "Email", "", true)],
    };
    assert_eq!(suggest(None, &snap, None).len(), 1);
}

#[test]
fn at_most_twelve_suggestions() {
    let mut snap = cart();
    for i in 0..40 {
        snap.items
            .push(item("StaticText", &format!("Product {i}"), "", true));
    }
    assert_eq!(suggest(None, &snap, None).len(), 12);
}

#[test]
fn toml_output_round_trips_through_the_parser() {
    let s = suggest(Some(&inventory()), &cart(), None);
    let toml = to_toml(&s);
    let parsed = parse_facts(&toml).expect("suggestions must be a valid facts file");
    assert_eq!(parsed.len(), s.len());
    assert!(toml.contains("# "), "{toml}");
}

#[test]
fn toml_escapes_quotes_and_backslashes() {
    let snap = Snapshot {
        url: "https://x.test/a".into(),
        items: vec![item("StaticText", r#"Say "hi" \ bye"#, "", true)],
    };
    let parsed = parse_facts(&to_toml(&suggest(None, &snap, None))).unwrap();
    assert_eq!(
        parsed[1].check,
        Check::Text {
            text: r#"Say "hi" \ bye"#.into()
        }
    );
}
