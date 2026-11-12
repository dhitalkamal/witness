//! frames from another site beyond plain facts: their popups (reported on the
//! tab, answered like top-level ones), their settling, and suggestions from them

mod common;

use std::collections::HashMap;
use std::process::Command;
use std::time::{Duration, Instant};

use witness::domain::Verdict;
use witness::domain::route::{Inputs, parse_route};
use witness::replay::{ReplayOptions, replay};

/// outer page on 127.0.0.1 framing `inner` served from localhost (another site)
async fn framed(inner: &str) -> String {
    let inner_port = common::serve::serve(HashMap::from([("/inner", inner.to_string())])).await;
    let outer = format!(
        "<!doctype html><main><h1>Shop</h1><iframe title=\"Pay\" src=\"http://localhost:{inner_port}/inner\" width=\"500\" height=\"300\"></iframe></main>"
    );
    let port = common::serve::serve(HashMap::from([("/", outer)])).await;
    format!("http://127.0.0.1:{port}/")
}

const CONFIRMING: &str = r#"<!doctype html><main>
<button type="button" id="b">Confirm order</button><p id="out"></p>
<script>
document.getElementById("b").addEventListener("click", () => {
  document.getElementById("out").textContent = confirm("Pay $10?") ? "Confirmed" : "Cancelled";
});
</script></main>"#;

#[tokio::test]
async fn replay_answers_a_popup_from_a_cross_site_frame() {
    let url = framed(CONFIRMING).await;
    let src = format!(
        "name = \"r\"\nstart = \"{url}\"\nallow_hosts = [\"127.0.0.1\"]\n\
         [[step]]\ndo = \"click\"\ntarget = {{ role = \"button\", name = \"Confirm order\" }}\n\
         dialog = {{ answer = \"accept\", message = \"Pay $10?\" }}\n\
         expect = [{{ text = \"Confirmed\" }}]\n"
    );
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let t = Instant::now();
    let out = replay(&parse_route(&src, &Inputs::default()).unwrap(), &opts)
        .await
        .unwrap();
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
}

#[tokio::test]
async fn check_reports_a_popup_from_a_cross_site_frame_quickly() {
    let url = framed(
        "<!doctype html><main><p>Card form</p><script>setTimeout(() => alert(\"Card expired\"), 600)</script></main>",
    )
    .await;
    let out = tokio::task::spawn_blocking(move || {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("f.toml");
        std::fs::write(&f, "[[fact]]\ntext = \"Card form\"\n").unwrap();
        let t = Instant::now();
        let o = Command::new(env!("CARGO_BIN_EXE_witness"))
            .arg("check")
            .arg(&f)
            .args(["--url", &url, "--settle-ms", "1200", "--receipts"])
            .arg(dir.path().join("r"))
            .output()
            .unwrap();
        (o, t.elapsed())
    })
    .await
    .unwrap();
    let (o, took) = out;
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("Card expired"), "{err}");
    assert!(took < Duration::from_secs(10), "{took:?}");
}

#[tokio::test]
async fn check_waits_for_a_busy_frame_to_settle() {
    // the frame shows a ticking spinner for 1.5s, then its result: the top page is
    // quiet the whole time, so waiting on it alone reads the frame too early
    let url = framed(
        r#"<!doctype html><main><p id="s">Loading</p><script>
let n = 0;
const t = setInterval(() => {
  n++;
  document.getElementById("s").textContent = "Loading " + n;
  if (n === 15) { clearInterval(t); document.getElementById("s").textContent = "Card ready"; }
}, 100);
</script></main>"#,
    )
    .await;
    let o = tokio::task::spawn_blocking(move || {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("f.toml");
        std::fs::write(&f, "[[fact]]\ntext = \"Card ready\"\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_witness"))
            .arg("check")
            .arg(&f)
            .args(["--url", &url, "--settle-ms", "0", "--receipts"])
            .arg(dir.path().join("r"))
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
}

#[tokio::test]
async fn a_frame_that_vanishes_while_settling_does_not_fail_the_step() {
    // like an ad slot that is torn down: clicking removes the busy frame
    let inner = r#"<!doctype html><p id="t"></p><script>
setInterval(() => { document.getElementById("t").textContent = Date.now(); }, 50);
</script>"#;
    let inner_port = common::serve::serve(HashMap::from([("/ad", inner.to_string())])).await;
    let outer = format!(
        r#"<!doctype html><main><button type="button" id="b">Close ad</button><p id="out"></p>
<iframe id="ad" title="Ad" src="http://localhost:{inner_port}/ad"></iframe>
<script>
document.getElementById("b").addEventListener("click", () => {{
  setTimeout(() => {{ document.getElementById("ad").remove(); document.getElementById("out").textContent = "Ad closed"; }}, 400);
}});
</script></main>"#
    );
    let port = common::serve::serve(HashMap::from([("/", outer)])).await;
    let src = format!(
        "name = \"r\"\nstart = \"http://127.0.0.1:{port}/\"\nallow_hosts = [\"127.0.0.1\"]\n\
         [[step]]\ndo = \"click\"\ntarget = {{ role = \"button\", name = \"Close ad\" }}\n\
         expect = [{{ text = \"Ad closed\" }}]\n"
    );
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let out = replay(&parse_route(&src, &Inputs::default()).unwrap(), &opts)
        .await
        .unwrap();
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn suggest_includes_frames_in_the_main_area_and_skips_side_ads() {
    let pay = common::serve::serve(HashMap::from([
        (
            "/pay",
            "<!doctype html><h2>Card details</h2><p>Visa ending 4242</p>".to_string(),
        ),
        (
            "/ad",
            "<!doctype html><h2>Big Sale</h2><p>Everything 50% off</p>".to_string(),
        ),
    ]))
    .await;
    let outer = format!(
        r#"<!doctype html><main><h1>Checkout</h1>
<iframe title="Payment" src="http://localhost:{pay}/pay"></iframe></main>
<aside><iframe title="Ad" src="http://localhost:{pay}/ad"></iframe></aside>"#
    );
    let port = common::serve::serve(HashMap::from([("/", outer)])).await;
    let agent = witness::cdp::Browser::launch(witness::cdp::LaunchOptions::default())
        .await
        .unwrap();
    agent
        .open(&format!("http://127.0.0.1:{port}/"), 300)
        .await
        .unwrap();
    let ep = agent.endpoint().to_string();
    let out = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_witness"))
            .args(["suggest", "--cdp", &ep, "--tab", "127.0.0.1"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    agent.close().await;
    let toml = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(toml.contains("Card details"), "{toml}{err}");
    assert!(toml.contains("Visa ending 4242"), "{toml}");
    assert!(
        !toml.contains("Big Sale") && !toml.contains("50% off"),
        "{toml}"
    );
}
