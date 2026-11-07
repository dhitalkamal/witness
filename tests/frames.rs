//! facts and replay inside iframes: same-site frames share the page's process,
//! frames from another site run in their own process and devtools session

mod common;

use std::collections::HashMap;

use witness::cdp::{Browser, LaunchOptions};
use witness::check::run;
use witness::domain::route::{Inputs, parse_route};
use witness::domain::{Verdict, parse_facts};
use witness::replay::{ReplayOptions, replay};

const INNER: &str = r#"<!doctype html><html><body><main>
<h2>Card details</h2>
<label>Card number <input id="card" value="4242"></label>
<label><input type="checkbox" id="save"> Save card</label>
<button type="button" id="pay">Pay now</button>
<p id="out"></p>
<script>
document.getElementById("pay").addEventListener("click", () => {
  document.getElementById("out").textContent = "Paid with " + document.getElementById("card").value;
});
</script>
</main></body></html>"#;

/// an outer page on 127.0.0.1 framing `inner_url`; returns the outer url
async fn site(inner_url: impl FnOnce(u16) -> String) -> String {
    let inner_port = common::serve::serve(HashMap::from([("/pay", INNER.to_string())])).await;
    let outer = format!(
        r#"<!doctype html><html><body><main><h1>Checkout</h1>
<div style="padding: 200px 0 0 400px"><iframe title="Payment" src="{}" width="600" height="400"></iframe></div>
</main></body></html>"#,
        inner_url(inner_port)
    );
    let port = common::serve::serve(HashMap::from([("/", outer)])).await;
    format!("http://127.0.0.1:{port}/")
}

async fn same_site() -> String {
    site(|p| format!("http://127.0.0.1:{p}/pay")).await
}

/// localhost and 127.0.0.1 are different sites, so chrome isolates the frame
async fn cross_site() -> String {
    // the marker lets check() know which kind of page it was given
    site(|p| format!("http://localhost:{p}/pay")).await + "?cross"
}

const FACTS: &str = r#"
[[fact]]
text = "Card details"
[[fact]]
field = "Card number"
value = "4242"
[[fact]]
element = { role = "button", name = "Pay now" }
[[fact]]
element = { role = "checkbox", name = "Save card", checked = false }
[[fact]]
text = "Checkout"
"#;

/// how many frames chrome runs in a process of their own
async fn isolated_frames(b: &Browser) -> usize {
    let c = witness::cdp::client::Client::connect(b.endpoint(), false)
        .await
        .unwrap();
    let t = c
        .call("Target.getTargets", serde_json::json!({}), None)
        .await
        .unwrap();
    t["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["type"] == "iframe")
        .count()
}

async fn check(url: &str) -> Vec<(Verdict, Option<String>)> {
    let b = Browser::launch(LaunchOptions::default()).await.unwrap();
    let mut page = b.open(url, 300).await.unwrap();
    // the cross-site page must really exercise the separate-process path
    let isolated = isolated_frames(&b).await;
    assert_eq!(
        isolated,
        usize::from(url.contains("cross")),
        "isolated frames: {isolated}"
    );
    let out = run(&mut page, &parse_facts(FACTS).unwrap()).await.0;
    b.close().await;
    out.into_iter().map(|r| (r.verdict, r.detail)).collect()
}

#[tokio::test]
async fn facts_see_inside_a_same_site_frame() {
    let got = check(&same_site().await).await;
    assert!(got.iter().all(|(v, _)| *v == Verdict::Yes), "{got:?}");
}

#[tokio::test]
async fn facts_see_inside_a_cross_site_frame() {
    let got = check(&cross_site().await).await;
    assert!(got.iter().all(|(v, _)| *v == Verdict::Yes), "{got:?}");
}

async fn pay(url: String) -> witness::replay::Replayed {
    let src = format!(
        r#"name = "pay"
start = "{url}"
allow_hosts = ["127.0.0.1"]
[[step]]
do = "type"
target = {{ role = "textbox", name = "Card number" }}
text = "5555"
[[step]]
do = "click"
target = {{ role = "checkbox", name = "Save card" }}
expect = [{{ element = {{ role = "checkbox", name = "Save card", checked = true }} }}]
[[step]]
do = "click"
target = {{ role = "button", name = "Pay now" }}
expect = [{{ text = "Paid with 5555" }}]
"#
    );
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    replay(&parse_route(&src, &Inputs::default()).unwrap(), &opts)
        .await
        .unwrap()
}

#[tokio::test]
async fn replay_acts_inside_a_same_site_frame() {
    let out = pay(same_site().await).await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn replay_acts_inside_a_cross_site_frame() {
    let out = pay(cross_site().await).await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn attached_check_sees_inside_a_cross_site_frame_and_changes_nothing() {
    let url = cross_site().await;
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent.open(&url, 300).await.unwrap();
    let before = agent.tabs().await.unwrap();
    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let mut page = viewer.inspect(Some("127.0.0.1")).await.unwrap();
    let got = run(&mut page, &parse_facts(FACTS).unwrap()).await.0;
    viewer.close().await;
    assert!(
        got.iter().all(|r| r.verdict == Verdict::Yes),
        "{:?}",
        got.iter()
            .map(|r| (r.verdict, &r.detail))
            .collect::<Vec<_>>()
    );
    assert_eq!(agent.tabs().await.unwrap(), before);
    agent.close().await;
}
