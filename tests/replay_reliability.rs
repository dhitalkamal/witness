//! replay on the awkward parts of real sites: covered buttons, slow results,
//! values that are only true for a moment, and targets that are not there.

use std::path::Path;
use std::time::{Duration, Instant};

use witness::domain::Verdict;
use witness::domain::route::{Inputs, parse_route};
use witness::replay::{ReplayOptions, Replayed, replay};

fn page(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", p.display())
}

async fn run(fixture: &str, steps: &str) -> Replayed {
    let src = format!(
        "name = \"r\"\nstart = \"{}\"\nallow_hosts = [\"file\"]\n{steps}",
        page(fixture)
    );
    let r = parse_route(&src, &Inputs::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let opts = ReplayOptions {
        receipts: dir.path().to_path_buf(),
        ..Default::default()
    };
    replay(&r, &opts).await.unwrap()
}

#[tokio::test]
async fn a_covered_button_is_not_clicked_and_not_passed() {
    // without facts a lost click used to read as "yes": the silent pass witness must never give
    let out = run(
        "covered.html",
        "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Submit\" }\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::Unknown, "{:?}", out.steps);
    let detail = out.steps[0].detail.clone().unwrap_or_default();
    assert!(
        detail.contains("covers") && detail.contains("Advert"),
        "{detail}"
    );
}

#[tokio::test]
async fn facts_are_rechecked_until_a_slow_result_arrives() {
    let steps = "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Start\" }\nexpect = [ { text = \"Hello World!\" } ]\n";
    let out = run("slow.html", steps).await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn the_wait_is_bounded_by_the_step() {
    let steps = "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Start\" }\nwait = 0.5\nexpect = [ { text = \"Hello World!\" } ]\n";
    let started = Instant::now();
    let out = run("slow.html", steps).await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "took {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_value_that_was_true_only_for_a_moment_does_not_pass() {
    let steps = "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Start\" }\nwait = 3\nexpect = [ { text = \"Hello World!\" } ]\n";
    let out = run("flicker.html", steps).await;
    assert_eq!(out.verdict, Verdict::No, "{:?}", out.steps);
}

#[tokio::test]
async fn a_missing_target_says_what_the_page_has_instead() {
    let out = run(
        "shop.html",
        "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Checkout\" }\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::No);
    let detail = out.steps[0].detail.clone().unwrap_or_default();
    assert!(
        detail.contains("Place order") && detail.contains("shop.html"),
        "{detail}"
    );
}

#[tokio::test]
async fn a_button_under_a_sticky_footer_is_scrolled_clear_then_clicked() {
    let steps = "[[step]]\ndo = \"click\"\ntarget = { role = \"button\", name = \"Send\" }\nexpect = [ { text = \"Sent\" } ]\n";
    let out = run("footer.html", steps).await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn a_target_without_a_name_is_found_by_role_and_near() {
    let out = run(
        "unnamed.html",
        "[[step]]\ndo = \"type\"\ntarget = { role = \"textbox\", near = \"Phone\" }\ntext = \"555\"\n\
         expect = [{ text = \"email= phone=555\" }]\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn a_target_without_a_name_or_near_refuses_to_guess() {
    let out = run(
        "unnamed.html",
        "[[step]]\ndo = \"type\"\ntarget = { role = \"textbox\" }\ntext = \"555\"\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::Unknown, "{:?}", out.steps);
    let why = out.steps[0].detail.clone().unwrap_or_default();
    assert!(why.contains("2 matches") && why.contains("near"), "{why}");
}

#[tokio::test]
async fn near_prefers_the_element_closest_to_the_text_beside_it() {
    let out = run(
        "flat.html",
        "[[step]]\ndo = \"click\"\ntarget = { role = \"checkbox\", near = \"checkbox 1\" }\n\
         expect = [{ element = { role = \"checkbox\", checked = true, count = 2 } }]\n\
         [[step]]\ndo = \"click\"\ntarget = { role = \"checkbox\", near = \"checkbox 2\" }\n\
         expect = [{ element = { role = \"checkbox\", checked = true, count = 1 } }]\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::Yes, "{:?}", out.steps);
}

#[tokio::test]
async fn text_on_both_sides_is_still_a_tie_and_refused() {
    // "Email [a] Phone [b]": a is just before Phone, b just after it
    let out = run(
        "flat.html",
        "[[step]]\ndo = \"type\"\ntarget = { role = \"textbox\", near = \"Phone\" }\ntext = \"555\"\n",
    )
    .await;
    assert_eq!(out.verdict, Verdict::Unknown, "{:?}", out.steps);
}
