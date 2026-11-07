//! `witness snapshot` and `witness suggest` end to end against a real chrome.

use std::path::{Path, PathBuf};
use std::process::Command;

fn demo(query: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.html");
    format!("file://{}{query}", p.display())
}

fn facts_file(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("facts.toml");
    std::fs::write(&p, body).unwrap();
    p
}

fn witness(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_witness"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[tokio::test]
async fn snapshot_needs_o_and_never_overwrites() {
    use witness::cdp::{Browser, LaunchOptions};
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent.open(&demo("?name=Kamal"), 300).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cdp = agent.endpoint().to_string();
    let no_o = witness(
        dir.path(),
        &["snapshot", "--cdp", &cdp, "--tab", "demo.html"],
    );
    assert_eq!(no_o.status.code(), Some(3));
    let snap = dir.path().join("before.json");
    let s = snap.to_str().unwrap();
    let first = witness(
        dir.path(),
        &["snapshot", "--cdp", &cdp, "--tab", "demo.html", "-o", s],
    );
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let body = std::fs::read_to_string(&snap).unwrap();
    assert!(body.contains("\"items\""));
    std::fs::write(&snap, "keep me").unwrap();
    let second = witness(
        dir.path(),
        &["snapshot", "--cdp", &cdp, "--tab", "demo.html", "-o", s],
    );
    assert_eq!(second.status.code(), Some(3));
    assert_eq!(std::fs::read_to_string(&snap).unwrap(), "keep me");
    agent.close().await;
}

#[tokio::test]
async fn suggested_facts_hold_on_the_page_they_came_from() {
    use witness::cdp::{Browser, LaunchOptions};
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&demo("?name=Kamal&bug=wrong-record"), 300)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cdp = agent.endpoint().to_string();
    let out = witness(
        dir.path(),
        &["suggest", "--cdp", &cdp, "--tab", "demo.html"],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let toml = String::from_utf8(out.stdout).unwrap();
    let facts = witness::domain::parse_facts(&toml).expect("suggest prints a valid facts file");
    // the facts a person would want for "record #2 now says Kamal" must be there
    use witness::domain::Check;
    let checks: Vec<Check> = facts.iter().map(|f| f.check.clone()).collect();
    for want in [
        Check::Field {
            name: "Name".into(),
            value: "Kamal".into(),
        },
        Check::Element {
            role: "heading".into(),
            name: "Profiles".into(),
        },
        Check::Text {
            text: "#2 Kamal".into(),
        },
        Check::Text {
            text: "Saved".into(),
        },
    ] {
        assert!(checks.contains(&want), "missing {want:?} in:\n{toml}");
    }
    // and nothing from inside the input box or the button label
    assert!(
        !checks.contains(&Check::Text {
            text: "Kamal".into()
        }),
        "{toml}"
    );
    assert!(
        !checks.contains(&Check::Text {
            text: "Save".into()
        }),
        "{toml}"
    );
    let file = facts_file(dir.path(), &toml);
    let check = witness(
        dir.path(),
        &[
            "check",
            file.to_str().unwrap(),
            "--cdp",
            &cdp,
            "--tab",
            "demo.html",
        ],
    );
    assert_eq!(
        check.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    agent.close().await;
}

#[tokio::test]
async fn unlike_drops_facts_another_page_also_satisfies() {
    use witness::cdp::{Browser, LaunchOptions};
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.json");
    // the same app before anything was saved: shares the heading, not the record
    let plain = Browser::launch(LaunchOptions::default()).await.unwrap();
    plain.open(&demo(""), 300).await.unwrap();
    let out = witness(
        dir.path(),
        &[
            "snapshot",
            "--cdp",
            plain.endpoint(),
            "--tab",
            "demo.html",
            "-o",
            other.to_str().unwrap(),
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    plain.close().await;

    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&demo("?name=Kamal&bug=wrong-record"), 300)
        .await
        .unwrap();
    let out = witness(
        dir.path(),
        &[
            "suggest",
            "--cdp",
            agent.endpoint(),
            "--tab",
            "demo.html",
            "--unlike",
            other.to_str().unwrap(),
        ],
    );
    agent.close().await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let toml = String::from_utf8(out.stdout).unwrap();
    assert!(toml.contains("#2 Kamal"), "{toml}");
    assert!(
        !toml.contains("\"Profiles\""),
        "shared heading should be gone:\n{toml}"
    );
}
