//! native popups during replay: declared ones get their answer, anything else is
//! dismissed and fails the step. none of them may stall chrome.

use std::path::Path;
use std::time::{Duration, Instant};

use witness::domain::Verdict;
use witness::domain::route::{Answer, Inputs, parse_route};
use witness::replay::{ReplayOptions, Replayed, replay};

fn page(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", p.display())
}

/// replay the steps, returning the outcome and the receipt text
async fn run(fixture: &str, steps: &str, inputs: Inputs) -> (Replayed, String) {
    let src = format!(
        "name = \"r\"\nstart = \"{}\"\nallow_hosts = [\"file\"]\n{steps}",
        page(fixture)
    );
    let r = parse_route(&src, &inputs).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    let out = replay(&r, &opts).await.unwrap();
    let receipt = std::fs::read_to_string(&out.receipt).unwrap();
    (out, receipt)
}

fn click(name: &str, dialog: &str, expect: &str) -> String {
    format!(
        "[[step]]\ndo = \"click\"\ntarget = {{ role = \"button\", name = \"{name}\" }}\n{dialog}expect = [{expect}]\n"
    )
}

#[tokio::test]
async fn a_declared_confirm_is_accepted_and_the_step_passes() {
    let t = Instant::now();
    let (out, _) = run(
        "dialog.html",
        &click(
            "Delete",
            "dialog = { answer = \"accept\", message = \"Delete Report.pdf?\" }\n",
            "{ text = \"Deleted\" }",
        ),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
    let popups = &out.steps[0].popups;
    assert_eq!(popups.len(), 1, "{popups:?}");
    assert_eq!(popups[0].message, "Delete Report.pdf?");
    assert_eq!(popups[0].answer, Answer::Accept);
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
}

#[tokio::test]
async fn a_declared_dismiss_cancels() {
    let (out, _) = run(
        "dialog.html",
        &click(
            "Delete",
            "dialog = { answer = \"dismiss\" }\n",
            "{ text = \"Kept\" }, { text = \"Report.pdf\" }",
        ),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn prompt_text_is_typed_and_a_secret_never_reaches_the_receipt() {
    let mut inputs = Inputs::default();
    inputs.env.insert("name".into(), "Q3-hush-plan".into());
    let steps = format!(
        "[inputs]\nname = {{ secret = true }}\n{}",
        click(
            "Rename",
            "dialog = { answer = \"accept\", text = \"{name}\" }\n",
            "{ text = \"Renamed to {name}\" }",
        )
    );
    let (out, receipt) = run("dialog.html", &steps, inputs).await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
    assert!(!receipt.contains("Q3-hush-plan"), "{receipt}");
}

#[tokio::test]
async fn an_undeclared_alert_fails_the_step_fast_with_its_message() {
    let t = Instant::now();
    let (out, _) = run(
        "dialog.html",
        &click("Save", "", "{ text = \"Saved at last\" }"),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    let why = out.steps[0].detail.clone().unwrap_or_default();
    assert!(why.contains("unexpected") && why.contains("Saved"), "{why}");
    // it used to wait 30s for chrome's input call
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
}

#[tokio::test]
async fn a_confirm_with_another_message_is_dismissed_not_accepted() {
    let (out, _) = run(
        "dialog.html",
        &click(
            "Delete",
            "dialog = { answer = \"accept\", message = \"Delete Draft.pdf?\" }\n",
            "{ text = \"Kept\" }",
        ),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    // the page shows Kept: the delete was refused, not confirmed
    assert_eq!(out.steps[0].popups[0].answer, Answer::Dismiss);
    let why = out.steps[0].detail.clone().unwrap_or_default();
    assert!(why.contains("Delete Draft.pdf?"), "{why}");
}

#[tokio::test]
async fn a_declared_popup_that_never_appears_fails_the_step() {
    let (out, _) = run(
        "dialog.html",
        &click(
            "Note",
            "dialog = { answer = \"accept\" }\n",
            "{ text = \"Noted\" }",
        ),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    let why = out.steps[0].detail.clone().unwrap_or_default();
    assert!(why.contains("none appeared"), "{why}");
}

#[tokio::test]
async fn an_alert_while_the_start_page_loads_is_reported_not_stalled_on() {
    let t = Instant::now();
    let (out, _) = run(
        "dialog-load.html",
        &click("Go", "", "{ text = \"Went\" }"),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    let why = out.steps[0].detail.clone().unwrap_or_default();
    assert!(why.contains("Your session will expire soon"), "{why}");
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
}

#[tokio::test]
async fn a_step_failed_by_a_popup_does_not_wait_for_its_facts() {
    // the dismissed confirm means "Deleted" can never appear; waiting 10s for it is waste
    let t = Instant::now();
    let (out, _) = run(
        "dialog.html",
        &click("Delete", "", "{ text = \"Deleted\" }"),
        Inputs::default(),
    )
    .await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
}
