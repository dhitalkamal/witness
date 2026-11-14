//! replay against a real chrome: a route acts on the shop fixture and checks
//! its facts after every step, stopping at the first step that is not all yes.

use std::path::Path;

use witness::domain::Verdict;
use witness::domain::route::{Inputs, parse_route};
use witness::replay::{ReplayOptions, replay};

fn shop() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop.html");
    format!("file://{}", p.display())
}

fn route(steps: &str) -> String {
    format!(
        "name = \"t\"\nstart = \"{}\"\nallow_hosts = [\"file\"]\n[inputs]\nname = {{}}\npin = {{ secret = true }}\n{steps}",
        shop()
    )
}

fn inputs() -> Inputs {
    let mut i = Inputs::default();
    i.plain.insert("name".into(), "Kamal".into());
    i.env.insert("pin".into(), "4471-secret".into());
    i
}

async fn run(steps: &str) -> (Vec<Verdict>, Verdict, String) {
    let r = parse_route(&route(steps), &inputs()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let out = replay(&r, &opts).await.expect("replay runs");
    let receipt = std::fs::read_to_string(&out.receipt).unwrap();
    (
        out.steps.iter().map(|s| s.verdict).collect(),
        out.verdict,
        receipt,
    )
}

const BUY: &str = r#"
[[step]]
do = "click"
target = { role = "button", name = "Add to cart", near = "Backpack" }
expect = [ { element = { role = "button", name = "Cart, 1 items" } } ]

[[step]]
do = "select"
target = { role = "combobox", name = "Sort products" }
option = "Price (low to high)"
expect = [ { text = "Sorted by Price (low to high)" } ]

[[step]]
do = "type"
target = { role = "textbox", name = "Name" }
text = "{name}"
expect = [ { field = "Name", value = "{name}" } ]

[[step]]
do = "type"
target = { role = "textbox", name = "Pin" }
text = "{pin}"

[[step]]
do = "click"
target = { role = "button", name = "Place order" }
expect = [ { url = "done\\.html" }, { text = "Order placed for {name}" }, { text = "Items: Backpack" } ]
"#;

#[tokio::test]
async fn a_correct_route_passes_every_step_across_a_real_navigation() {
    let (steps, all, receipt) = run(BUY).await;
    assert_eq!(steps, vec![Verdict::Yes; 5], "{receipt}");
    assert_eq!(all, Verdict::Yes);
    // the secret was typed, but never written down
    assert!(!receipt.contains("4471-secret"), "{receipt}");
    assert!(receipt.contains("***"), "{receipt}");
}

#[tokio::test]
async fn a_wrong_expectation_stops_the_route_at_that_step() {
    let broken = BUY.replace("Cart, 1 items", "Cart, 2 items");
    let (steps, all, _) = run(&broken).await;
    assert_eq!(steps, vec![Verdict::No], "later steps must not run");
    assert_eq!(all, Verdict::No);
}

#[tokio::test]
async fn same_named_targets_without_near_are_never_guessed() {
    let steps =
        "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Add to cart\" }\n";
    let (v, all, receipt) = run(steps).await;
    assert_eq!(v, vec![Verdict::Unknown]);
    assert_eq!(all, Verdict::Unknown);
    assert!(
        receipt.contains("3 "),
        "the count of matches is reported: {receipt}"
    );
}

#[tokio::test]
async fn a_missing_target_fails_the_step() {
    let steps = "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Remove\" }\n";
    let (v, _, receipt) = run(steps).await;
    assert_eq!(v, vec![Verdict::No]);
    assert!(receipt.contains("Remove"), "{receipt}");
}

#[tokio::test]
async fn goto_outside_allow_hosts_is_refused_before_any_navigation() {
    let r = parse_route(
        &route("[[step]]\ndo = \"goto\"\nurl = \"http://127.0.0.1:9/elsewhere\"\n"),
        &inputs(),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let err = replay(&r, &opts).await.expect_err("must refuse");
    assert!(err.to_string().contains("allow_hosts"), "{err}");
}

#[tokio::test]
async fn an_in_page_navigation_does_not_wait_for_a_load_that_never_comes() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spa.html");
    let src = format!(
        "name = \"spa\"\nstart = \"file://{}\"\nallow_hosts = [\"file\"]\n[[step]]\ndo = \"click\"\ntarget = {{ role = \"button\", name = \"Log in\" }}\nexpect = [ {{ url = \"view=inventory\" }}, {{ element = {{ role = \"heading\", name = \"Inventory\" }} }} ]\n",
        p.display()
    );
    let r = parse_route(&src, &Inputs::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let started = std::time::Instant::now();
    let out = replay(&r, &opts).await.unwrap();
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_slowed_highlighted_run_behaves_like_a_normal_one() {
    // the --show path minus the window: pauses and highlights before each action
    let r = parse_route(&route(BUY), &inputs()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        slow_ms: 60,
        ..Default::default()
    };
    let out = replay(&r, &opts).await.unwrap();
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}
