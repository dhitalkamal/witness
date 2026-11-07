//! judging element facts with states and counts, without a browser

use std::collections::BTreeMap;

use super::element::{Found, judge};
use crate::domain::{Check, State, Verdict, parse_facts};

fn found(name: &str, states: &[(State, Option<bool>)]) -> Found {
    Found {
        name: name.into(),
        states: states.iter().copied().collect::<BTreeMap<_, _>>(),
    }
}

fn check(src: &str) -> Check {
    parse_facts(&format!("[[fact]]\nelement = {src}\n")).unwrap()[0]
        .check
        .clone()
}

fn verdict(src: &str, page: &[Found]) -> (Verdict, Option<String>) {
    let (v, _evidence, detail) = judge(&check(src), page);
    (v, detail)
}

#[test]
fn a_plain_element_needs_one_match() {
    let page = [found("Pay", &[])];
    assert_eq!(
        verdict("{ role = \"button\", name = \"Pay\" }", &page).0,
        Verdict::Yes
    );
    let (v, why) = verdict("{ role = \"button\", name = \"Pay\" }", &[]);
    assert_eq!(v, Verdict::No);
    assert!(why.unwrap().contains("no button named \"Pay\""));
}

#[test]
fn states_must_all_hold_on_one_element() {
    let on = [found("Remember me", &[(State::Checked, Some(true))])];
    let off = [found("Remember me", &[(State::Checked, Some(false))])];
    let fact = "{ role = \"checkbox\", name = \"Remember me\", checked = true }";
    assert_eq!(verdict(fact, &on).0, Verdict::Yes);
    let (v, why) = verdict(fact, &off);
    assert_eq!(v, Verdict::No);
    assert!(why.unwrap().contains("not checked"));
    let unchecked = "{ role = \"checkbox\", name = \"Remember me\", checked = false }";
    assert_eq!(verdict(unchecked, &off).0, Verdict::Yes);
}

#[test]
fn a_missing_state_reads_as_false() {
    // a tab that is not selected often has no selected property at all
    let page = [found("Billing", &[])];
    assert_eq!(
        verdict(
            "{ role = \"tab\", name = \"Billing\", selected = false }",
            &page
        )
        .0,
        Verdict::Yes
    );
    assert_eq!(
        verdict(
            "{ role = \"tab\", name = \"Billing\", selected = true }",
            &page
        )
        .0,
        Verdict::No
    );
}

#[test]
fn a_mixed_checkbox_is_neither_checked_nor_unchecked() {
    let page = [found("Select all", &[(State::Checked, None)])];
    for want in ["true", "false"] {
        let (v, why) = verdict(
            &format!("{{ role = \"checkbox\", name = \"Select all\", checked = {want} }}"),
            &page,
        );
        assert_eq!(v, Verdict::No, "checked = {want}");
        assert!(why.unwrap().contains("mixed"));
    }
}

#[test]
fn count_is_exact() {
    let rows = [found("a", &[]), found("b", &[]), found("c", &[])];
    assert_eq!(
        verdict("{ role = \"row\", count = 3 }", &rows).0,
        Verdict::Yes
    );
    let (v, why) = verdict("{ role = \"row\", count = 2 }", &rows);
    assert_eq!(v, Verdict::No);
    let why = why.unwrap();
    assert!(why.contains('3') && why.contains('2'), "{why}");
    assert_eq!(
        verdict("{ role = \"row\", count = 0 }", &[]).0,
        Verdict::Yes
    );
}

#[test]
fn count_applies_after_states() {
    let boxes = [
        found("a", &[(State::Checked, Some(true))]),
        found("b", &[(State::Checked, Some(false))]),
        found("c", &[(State::Checked, Some(true))]),
    ];
    assert_eq!(
        verdict("{ role = \"checkbox\", checked = true, count = 2 }", &boxes).0,
        Verdict::Yes
    );
}
