//! --fresh: check in witness's own chrome, loaded from the server with the
//! agent's cookies, instead of trusting what the agent's tab shows

mod common;

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::serve::{Reply, serve_fn};
use serde_json::json;
use witness::cdp::client::Client;
use witness::cdp::{Browser, LaunchOptions};

const SECRET: &str = "s3cret-v4lue";

/// witness check against the agent's chrome; (exit code, stderr, receipt text)
fn check(endpoint: &str, tab: &str, facts: &str, extra: &[&str]) -> (i32, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("f.toml");
    std::fs::write(&f, facts).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_witness"))
        .arg("check")
        .arg(&f)
        .args(["--cdp", endpoint, "--tab", tab, "--receipts"])
        .arg(dir.path().join("r"))
        .args(extra)
        .output()
        .unwrap();
    let receipt = std::fs::read_dir(dir.path().join("r"))
        .map(|d| {
            d.filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
                .collect::<String>()
        })
        .unwrap_or_default();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        receipt,
    )
}

/// change the agent's tab locally, like an optimistic update the server never stored
async fn lie_in_tab(b: &Browser, tab: &str, js: &str) {
    let c = Client::connect(b.endpoint(), false).await.unwrap();
    let t = b
        .tabs()
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.url.contains(tab))
        .unwrap();
    let a = c
        .call(
            "Target.attachToTarget",
            json!({ "targetId": t.id, "flatten": true }),
            None,
        )
        .await
        .unwrap();
    let s = a["sessionId"].as_str().unwrap();
    c.call("Runtime.evaluate", json!({ "expression": js }), Some(s))
        .await
        .unwrap();
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

#[tokio::test]
async fn a_fresh_look_catches_what_only_the_agents_tab_shows() {
    let port = serve_fn(|_, _| {
        Reply::page("<main><ul aria-label=\"Saved\"><li>#1 Alice</li><li>#2 Bob</li></ul></main>")
    })
    .await;
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&format!("http://127.0.0.1:{port}/profiles"), 100)
        .await
        .unwrap();
    lie_in_tab(
        &agent,
        "profiles",
        "document.querySelector('li').textContent = '#1 Ada'",
    )
    .await;
    let facts = "[[fact]]\nelement = { role = \"listitem\", name = \"#1 Ada\" }\n";
    let ep = agent.endpoint().to_string();
    let (tab_says, _, _) = blocking({
        let ep = ep.clone();
        move || check(&ep, "profiles", facts, &[])
    })
    .await;
    let (fresh_says, err, receipt) =
        blocking(move || check(&ep, "profiles", facts, &["--fresh"])).await;
    // the agent's tab is fooled, which is why --fresh exists
    assert_eq!(tab_says, 0);
    assert_eq!(fresh_says, 1, "{err}");
    assert!(receipt.contains("\"mode\": \"fresh\""), "{receipt}");
    agent.close().await;
}

fn account_server() -> impl Fn(&str, &str) -> Reply + Send + Sync + 'static {
    |path, req| {
        let has_session = req
            .lines()
            .any(|l| l.to_ascii_lowercase().starts_with("cookie:") && l.contains(SECRET));
        match path {
            "/login" => Reply {
                status: 200,
                headers: vec![(
                    "set-cookie".into(),
                    format!("session={SECRET}; Path=/; HttpOnly"),
                )],
                body: "<main><p>Logged in</p></main>".into(),
            },
            "/account" if has_session => Reply::page("<main><h1>Welcome back, Ada</h1></main>"),
            _ => Reply::redirect("/login"),
        }
    }
}

#[tokio::test]
async fn cookies_carry_over_and_never_reach_the_receipt_or_the_log() {
    let port = serve_fn(account_server()).await;
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&format!("http://127.0.0.1:{port}/login"), 100)
        .await
        .unwrap();
    agent
        .open(&format!("http://127.0.0.1:{port}/account"), 100)
        .await
        .unwrap();
    let ep = agent.endpoint().to_string();
    let facts = "[[fact]]\ntext = \"Welcome back, Ada\"\n";
    let (code, err, receipt) =
        blocking(move || check(&ep, "account", facts, &["--fresh", "-v"])).await;
    assert_eq!(code, 0, "{err}");
    assert!(!receipt.contains(SECRET), "cookie value in receipt");
    assert!(!err.contains(SECRET), "cookie value in the -v log");
    agent.close().await;
}

#[tokio::test]
async fn a_fresh_load_that_lands_elsewhere_is_unknown_not_no() {
    // the page works once, then the session is gone: the fresh load is sent to /login
    let hits = AtomicUsize::new(0);
    let port = serve_fn(move |path, _| match path {
        "/order" if hits.fetch_add(1, Ordering::SeqCst) == 0 => {
            Reply::page("<main><p>Order 42 placed</p></main>")
        }
        "/order" => Reply::redirect("/login"),
        _ => Reply::page("<main><p>Please log in</p></main>"),
    })
    .await;
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&format!("http://127.0.0.1:{port}/order"), 100)
        .await
        .unwrap();
    let ep = agent.endpoint().to_string();
    let facts = "[[fact]]\ntext = \"Order 42 placed\"\n";
    let (code, err, _) = blocking(move || check(&ep, "order", facts, &["--fresh"])).await;
    assert_eq!(
        code, 2,
        "a login page is not evidence of a missing order: {err}"
    );
    assert!(err.contains("/login"), "{err}");
    agent.close().await;
}
