//! element facts with states and counts, read from real chrome

use std::path::Path;

use witness::cdp::{Browser, LaunchOptions};
use witness::check::run;
use witness::domain::{Verdict, parse_facts};

async fn verdicts(facts: &str) -> Vec<(Verdict, Option<String>)> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/states.html");
    let b = Browser::launch(LaunchOptions::default()).await.unwrap();
    let mut page = b
        .open(&format!("file://{}", p.display()), 100)
        .await
        .unwrap();
    let facts = parse_facts(facts).unwrap();
    let out = run(&mut page, &facts).await.0;
    b.close().await;
    out.into_iter().map(|r| (r.verdict, r.detail)).collect()
}

fn el(body: &str) -> String {
    format!("[[fact]]\nelement = {{ {body} }}\n")
}

#[tokio::test]
async fn states_are_read_from_the_accessibility_tree() {
    let cases = [
        (
            "role = \"checkbox\", name = \"Remember me\", checked = true",
            Verdict::Yes,
        ),
        (
            "role = \"checkbox\", name = \"Send news\", checked = false",
            Verdict::Yes,
        ),
        (
            "role = \"checkbox\", name = \"Send news\", checked = true",
            Verdict::No,
        ),
        (
            "role = \"checkbox\", name = \"Select all\", checked = true",
            Verdict::No,
        ),
        (
            "role = \"checkbox\", name = \"Select all\", checked = false",
            Verdict::No,
        ),
        (
            "role = \"tab\", name = \"Profile\", selected = true",
            Verdict::Yes,
        ),
        (
            "role = \"tab\", name = \"Billing\", selected = false",
            Verdict::Yes,
        ),
        (
            "role = \"button\", name = \"Pay\", disabled = true",
            Verdict::Yes,
        ),
        (
            "role = \"button\", name = \"More options\", expanded = false",
            Verdict::Yes,
        ),
        (
            "role = \"button\", name = \"More options\", disabled = false",
            Verdict::Yes,
        ),
    ];
    let facts: String = cases.iter().map(|(c, _)| el(c)).collect();
    let got = verdicts(&facts).await;
    for ((case, want), (v, why)) in cases.iter().zip(&got) {
        assert_eq!(v, want, "{case}: {why:?}");
    }
    // the reason names the actual state
    assert!(
        got[2].1.as_deref().unwrap_or("").contains("not checked"),
        "{:?}",
        got[2]
    );
    assert!(
        got[3].1.as_deref().unwrap_or("").contains("mixed"),
        "{:?}",
        got[3]
    );
}

#[tokio::test]
async fn counts_are_exact() {
    let cases = [
        // header row plus two item rows
        ("role = \"row\", count = 3", Verdict::Yes),
        ("role = \"row\", count = 2", Verdict::No),
        (
            "role = \"listitem\", name = \"Backpack\", count = 2",
            Verdict::Yes,
        ),
        (
            "role = \"listitem\", name = \"Bike Light\", count = 1",
            Verdict::Yes,
        ),
        (
            "role = \"listitem\", name = \"Water Bottle\", count = 0",
            Verdict::Yes,
        ),
        (
            "role = \"checkbox\", checked = true, count = 1",
            Verdict::Yes,
        ),
    ];
    let facts: String = cases.iter().map(|(c, _)| el(c)).collect();
    for ((case, want), (v, why)) in cases.iter().zip(verdicts(&facts).await) {
        assert_eq!(v, *want, "{case}: {why:?}");
    }
}

#[tokio::test]
async fn evidence_names_elements_matched_by_their_text() {
    // list items have no accessible name; they match on visible text, and the
    // evidence must show that text, not an empty name
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/states.html");
    let b = Browser::launch(LaunchOptions::default()).await.unwrap();
    let mut page = b
        .open(&format!("file://{}", p.display()), 100)
        .await
        .unwrap();
    let facts = parse_facts(&el("role = \"listitem\", name = \"Bike Light\"")).unwrap();
    let out = run(&mut page, &facts).await.0;
    b.close().await;
    assert_eq!(
        out[0].evidence.as_deref(),
        Some("listitem \"Bike Light\""),
        "{out:?}"
    );
}
