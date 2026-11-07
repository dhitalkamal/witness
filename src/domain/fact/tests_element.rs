//! element facts with states (checked, selected, disabled, expanded) and counts

use super::*;

fn one(src: &str) -> Result<Fact> {
    let mut f = parse_facts(src)?;
    Ok(f.remove(0))
}

#[test]
fn a_plain_element_has_no_states_or_count() {
    let f = one("[[fact]]\nelement = { role = \"button\", name = \"Pay\" }\n").unwrap();
    assert_eq!(f.check, Check::element("button", "Pay"));
}

#[test]
fn states_and_count_are_parsed() {
    let f = one(
        "[[fact]]\nelement = { role = \"checkbox\", name = \"Remember me\", checked = true, disabled = false }\n",
    )
    .unwrap();
    let Check::Element {
        role,
        name,
        states,
        count,
    } = f.check
    else {
        panic!("element")
    };
    assert_eq!(
        (role.as_str(), name.as_deref()),
        ("checkbox", Some("Remember me"))
    );
    assert_eq!(
        states,
        BTreeMap::from([(State::Checked, true), (State::Disabled, false)])
    );
    assert_eq!(count, None);

    let f = one("[[fact]]\nelement = { role = \"row\", count = 3 }\n").unwrap();
    let Check::Element { name, count, .. } = f.check else {
        panic!("element")
    };
    assert_eq!((name, count), (None, Some(3)));

    let f = one(
        "[[fact]]\nelement = { role = \"tab\", name = \"Billing\", selected = true, expanded = false, count = 1 }\n",
    )
    .unwrap();
    let Check::Element { states, count, .. } = f.check else {
        panic!("element")
    };
    assert_eq!(states.len(), 2);
    assert_eq!(count, Some(1));
}

#[test]
fn name_may_only_be_left_out_with_a_count() {
    let e = format!(
        "{:#}",
        one("[[fact]]\nelement = { role = \"row\" }\n").unwrap_err()
    );
    assert!(e.contains("name") && e.contains("count"), "{e}");
    let e = format!(
        "{:#}",
        one("[[fact]]\nelement = { role = \"checkbox\", checked = true }\n").unwrap_err()
    );
    assert!(e.contains("name"), "{e}");
}

#[test]
fn unknown_states_and_bad_counts_are_errors() {
    for (src, why) in [
        (
            "element = { role = \"button\", name = \"A\", pressed = true }",
            "pressed",
        ),
        ("element = { role = \"row\", count = -1 }", "count"),
        (
            "element = { role = \"button\", name = \"A\", checked = \"yes\" }",
            "checked",
        ),
    ] {
        let e = format!("{:#}", one(&format!("[[fact]]\n{src}\n")).unwrap_err());
        // shape errors point at the line, value errors at the fact; both locate it
        assert!(
            (e.contains("fact 1") || e.contains("line 2")) && e.contains(why),
            "{src}: {e}"
        );
    }
}

#[test]
fn receipts_show_states_and_count_only_when_given() {
    let plain = serde_json::to_string(&Check::element("button", "Pay")).unwrap();
    assert_eq!(plain, r#"{"kind":"element","role":"button","name":"Pay"}"#);
    let f =
        one("[[fact]]\nelement = { role = \"checkbox\", name = \"A\", checked = true }\n").unwrap();
    let s = serde_json::to_string(&f.check).unwrap();
    assert!(s.contains(r#""states":{"checked":true}"#), "{s}");
}
