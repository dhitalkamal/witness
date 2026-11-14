//! end-to-end: real chrome, real cdp, the demo app with planted silent bugs.
//! needs chrome-headless-shell or chrome; set WITNESS_CHROME to override.

use std::path::Path;

use witness::cdp::{Browser, LaunchOptions};
use witness::check::run;
use witness::domain::{Verdict, parse_facts};

fn fixture(name: &str, query: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}{}", path.display(), query)
}

// what a careful checker asserts after "save Kamal into record #1"
const GOOD_FACTS: &str = r##"
[[fact]]
url = "demo\\.html"
[[fact]]
field = "Name"
value = "Kamal"
[[fact]]
text = "Saved"
[[fact]]
element = { role = "listitem", name = "#1 Kamal" }
[[fact]]
element = { role = "listitem", name = "#1 Alice" }
not = true
"##;

async fn check(url: &str, facts: &str) -> Vec<Verdict> {
    let browser = Browser::launch(LaunchOptions::default())
        .await
        .expect("chrome launches");
    let mut page = browser.open(url, 300).await.expect("page opens");
    let facts = parse_facts(facts).unwrap();
    let (results, _) = run(&mut page, &facts).await;
    browser.close().await;
    results.iter().map(|r| r.verdict).collect()
}

#[tokio::test]
async fn working_app_passes_every_fact() {
    use Verdict::*;
    let got = check(&fixture("demo.html", "?name=Kamal"), GOOD_FACTS).await;
    assert_eq!(got, vec![Yes, Yes, Yes, Yes, Yes]);
}

#[tokio::test]
async fn each_planted_bug_is_caught_by_the_record_facts() {
    use Verdict::*;
    for bug in ["silent-save", "wrong-record", "stale-toast"] {
        let got = check(
            &fixture("demo.html", &format!("?name=Kamal&bug={bug}")),
            GOOD_FACTS,
        )
        .await;
        // the toast and the typed field look fine: a naive check would pass
        assert_eq!(&got[..3], &[Yes, Yes, Yes], "{bug}");
        // the stored record tells the truth
        assert_eq!(got[3], No, "{bug}: #1 Kamal should be missing");
        // record #1 was never touched, so "Alice is gone" is false in every bug mode
        assert_eq!(got[4], No, "{bug}: #1 Alice should still be there");
    }
}

#[tokio::test]
async fn hostile_page_cannot_fake_a_yes() {
    use Verdict::*;
    let facts = "[[fact]]\ntext = \"Order submitted\"\n[[fact]]\ntext = \"Nothing to see here\"\n";
    let got = check(&fixture("hostile.html", ""), facts).await;
    assert_eq!(got, vec![No, Yes]);
}

#[tokio::test]
async fn unreachable_page_fails_to_open() {
    let browser = Browser::launch(LaunchOptions::default()).await.unwrap();
    let result = browser
        .open("http://127.0.0.1:9/nothing-listens-here", 0)
        .await;
    browser.close().await;
    // opening fails loudly instead of checking chrome's error page
    assert!(result.is_err(), "expected a navigation error");
}

#[tokio::test]
async fn number_password_and_empty_fields_are_read_honestly() {
    use Verdict::*;
    let facts = r#"
[[fact]]
field = "Quantity"
value = "5"
[[fact]]
field = "Password"
value = "hunter2"
[[fact]]
field = "Note"
value = ""
[[fact]]
field = "Password"
value = "x"
not = true
"#;
    let got = check(&fixture("fields.html", ""), facts).await;
    // a hidden value can be neither confirmed nor denied, even under `not`
    assert_eq!(got, vec![Yes, Unknown, Yes, Unknown]);
}

#[tokio::test]
async fn invisible_chrome_uses_the_same_desktop_size_as_show_mode() {
    // layouts differ by viewport; replays must see what a visible run sees
    let got = check(
        &fixture("size.html", ""),
        "[[fact]]\ntext = \"width 1280\"\n",
    )
    .await;
    assert_eq!(got, vec![Verdict::Yes]);
}
