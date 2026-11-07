//! native popups during check: chrome freezes a tab while a popup is open, so
//! every read hangs. check never answers popups (it only observes), so it must
//! report unknown quickly instead of stalling, and leave the popup where it is.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;
use witness::cdp::client::Client;
use witness::cdp::{Browser, LaunchOptions};

fn page(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", p.display())
}

/// run witness check with one text fact; returns (exit code, stderr, seconds)
fn check(args: &[&str]) -> (i32, String, f64) {
    let dir = tempfile::tempdir().unwrap();
    let facts = dir.path().join("f.toml");
    std::fs::write(&facts, "[[fact]]\ntext = \"Dashboard\"\n").unwrap();
    let t = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_witness"))
        .arg("check")
        .arg(&facts)
        .args(args)
        .arg("--receipts")
        .arg(dir.path().join("r"))
        .output()
        .unwrap();
    let receipts = std::fs::read_dir(dir.path().join("r")).map_or(0, |d| d.count());
    assert_eq!(receipts, 1, "a receipt is written even when blocked");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        t.elapsed().as_secs_f64(),
    )
}

#[test]
fn a_popup_while_the_page_loads_is_unknown_with_its_message() {
    let (code, err, secs) = check(&["--url", &page("dialog-load.html")]);
    assert_eq!(code, 2, "unknown, not a tool error: {err}");
    assert!(err.contains("Your session will expire soon"), "{err}");
    assert!(secs < 10.0, "used to wait 30s: {secs}");
}

#[test]
fn a_popup_after_the_page_loads_is_unknown_with_its_message() {
    // the alert opens 1s after load, while witness settles and reads
    let (code, err, secs) = check(&["--url", &page("dialog-late.html"), "--settle-ms", "1500"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("Your session will expire soon"), "{err}");
    assert!(secs < 10.0, "{secs}");
}

#[test]
fn a_popup_during_the_check_itself_is_unknown_with_its_message() {
    // opened at once (settle 0), then the alert lands while witness waits for quiet
    let (code, err, secs) = check(&["--url", &page("dialog-during.html"), "--settle-ms", "0"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("Your session will expire soon"), "{err}");
    assert!(secs < 10.0, "{secs}");
}

#[tokio::test]
async fn attached_check_of_a_frozen_tab_is_unknown_and_leaves_the_popup_open() {
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent.open(&page("dialog-late.html"), 0).await.unwrap();
    // let the alert open in the agent's tab
    tokio::time::sleep(Duration::from_millis(2000)).await;
    let endpoint = agent.endpoint().to_string();
    let (code, err, secs) =
        tokio::task::spawn_blocking(move || check(&["--cdp", &endpoint, "--tab", "dialog-late"]))
            .await
            .unwrap();
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("popup"), "{err}");
    assert!(secs < 15.0, "{secs}");

    // the popup is still there for the agent: the tab stays frozen. (a new
    // session cannot answer or even see a popup opened before it attached,
    // so a frozen tab is the observable proof that witness did not close it)
    let c = Client::connect(agent.endpoint(), false).await.unwrap();
    let tab = agent
        .tabs()
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.url.contains("dialog-late"))
        .unwrap();
    let a = c
        .call(
            "Target.attachToTarget",
            json!({ "targetId": tab.id, "flatten": true }),
            None,
        )
        .await
        .unwrap();
    let s = a["sessionId"].as_str().unwrap();
    let probe = tokio::time::timeout(
        Duration::from_secs(2),
        c.call("Runtime.evaluate", json!({ "expression": "1" }), Some(s)),
    )
    .await;
    assert!(probe.is_err(), "the tab answered: the popup was closed");
    agent.close().await;
}
