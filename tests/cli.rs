//! the witness binary end to end: exit codes and the receipt it leaves behind.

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

const FACTS: &str = r##"
[[fact]]
text = "Saved"
[[fact]]
element = { role = "listitem", name = "#1 Kamal" }
"##;

fn witness(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_witness"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn receipts(dir: &Path) -> Vec<serde_json::Value> {
    let rdir = dir.join(".witness/receipts");
    let Ok(entries) = std::fs::read_dir(rdir) else {
        return vec![];
    };
    entries
        .flatten()
        .map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap())
        .collect()
}

#[test]
fn passing_check_exits_0_and_writes_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let out = witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--url",
            &demo("?name=Kamal"),
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = receipts(dir.path());
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["verdict"], "yes");
    assert_eq!(r[0]["facts"].as_array().unwrap().len(), 2);
    assert_eq!(r[0]["dom_sha256"].as_str().unwrap().len(), 64);
    assert!(r[0]["url_final"].as_str().unwrap().contains("demo.html"));
}

#[test]
fn silent_bug_exits_1_and_names_the_failed_fact() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let out = witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--url",
            &demo("?name=Kamal&bug=silent-save"),
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("no") && stderr.contains("#1 Kamal"),
        "{stderr}"
    );
    let r = receipts(dir.path());
    assert_eq!(r[0]["verdict"], "no");
    assert_eq!(r[0]["facts"][1]["verdict"], "no");
}

#[test]
fn bad_facts_file_exits_3_without_launching_chrome() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), "[[fact]]\ntxt = \"typo\"\n");
    let out = witness(
        dir.path(),
        &["check", facts.to_str().unwrap(), "--url", "about:blank"],
    );
    assert_eq!(out.status.code(), Some(3));
    assert!(receipts(dir.path()).is_empty());
}

#[test]
fn usage_errors_exit_3_not_2() {
    // 2 means "unknown verdict", so a typo in the command line must not look like one
    let dir = tempfile::tempdir().unwrap();
    let out = witness(dir.path(), &["check"]);
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn unreachable_url_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let out = witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--url",
            "http://127.0.0.1:9/",
        ],
    );
    assert_eq!(out.status.code(), Some(3));
}

#[tokio::test]
async fn cdp_flag_checks_an_existing_tab_and_records_attach_mode() {
    use witness::cdp::{Browser, LaunchOptions};
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&demo("?name=Kamal&bug=wrong-record"), 300)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let out = witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--cdp",
            agent.endpoint(),
            "--tab",
            "demo.html",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = receipts(dir.path());
    assert_eq!(r[0]["mode"], "attach");
    assert!(r[0]["url_requested"].is_null());
    assert!(
        r[0]["url_final"]
            .as_str()
            .unwrap()
            .contains("bug=wrong-record")
    );
    // the agent's browser survived the check
    assert!(
        agent
            .tabs()
            .await
            .unwrap()
            .iter()
            .any(|t| t.url.contains("demo.html"))
    );
    agent.close().await;
}

#[test]
fn launch_mode_is_recorded_too() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--url",
            &demo("?name=Kamal"),
        ],
    );
    assert_eq!(receipts(dir.path())[0]["mode"], "launch");
}

#[test]
fn url_and_cdp_are_mutually_exclusive_and_one_is_required() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let f = facts.to_str().unwrap();
    let both = witness(
        dir.path(),
        &[
            "check",
            f,
            "--url",
            "about:blank",
            "--cdp",
            "http://127.0.0.1:9",
        ],
    );
    assert_eq!(both.status.code(), Some(3));
    let neither = witness(dir.path(), &["check", f]);
    assert_eq!(neither.status.code(), Some(3));
}

#[test]
fn remote_cdp_address_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let facts = facts_file(dir.path(), FACTS);
    let out = witness(
        dir.path(),
        &[
            "check",
            facts.to_str().unwrap(),
            "--cdp",
            "http://10.0.0.5:9222",
        ],
    );
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"));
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
    assert!(facts.len() >= 3, "{toml}");
    assert!(toml.contains("#2 Kamal"), "{toml}");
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
