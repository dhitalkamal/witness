//! attach mode against real chrome: witness checks a tab it did not open and
//! leaves the browser exactly as it found it.

use std::path::Path;

use witness::cdp::{Browser, LaunchOptions};
use witness::check::run;
use witness::domain::{Verdict, parse_facts};

fn demo(query: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.html");
    format!("file://{}{query}", p.display())
}

const FACTS: &str = r##"
[[fact]]
text = "Saved"
[[fact]]
element = { role = "listitem", name = "#1 Kamal" }
"##;

/// the "agent" browser: launched and driven by someone else
async fn agent_browser() -> Browser {
    let b = Browser::launch(LaunchOptions::default()).await.unwrap();
    // the page stays open in chrome after the handle drops
    b.open(&demo("?name=Kamal&bug=wrong-record"), 300)
        .await
        .unwrap();
    b
}

#[tokio::test]
async fn attached_check_reads_the_agents_tab_and_changes_nothing() {
    let agent = agent_browser().await;
    let before = agent.tabs().await.unwrap();

    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let mut page = viewer.inspect(Some("demo.html")).await.unwrap();
    let facts = parse_facts(FACTS).unwrap();
    let verdicts: Vec<_> = run(&mut page, &facts)
        .await
        .0
        .iter()
        .map(|r| r.verdict)
        .collect();
    assert_eq!(verdicts, vec![Verdict::Yes, Verdict::No]);
    viewer.close().await;

    // same tabs, same urls, and the agent's browser is still alive
    assert_eq!(agent.tabs().await.unwrap(), before);
    agent.close().await;
}

#[tokio::test]
async fn attach_mode_refuses_to_navigate() {
    let agent = agent_browser().await;
    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let err = viewer
        .open("about:blank", 0)
        .await
        .err()
        .expect("open must be refused");
    assert!(err.to_string().contains("read-only"), "{err}");
    viewer.close().await;
    agent.close().await;
}

#[tokio::test]
async fn http_address_is_discovered_and_ambiguous_tabs_are_refused() {
    let agent = agent_browser().await;
    // ws://127.0.0.1:PORT/devtools/browser/ID -> http://127.0.0.1:PORT
    let port = agent
        .endpoint()
        .split(':')
        .nth(2)
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let viewer = Browser::attach(&format!("http://127.0.0.1:{port}"), false)
        .await
        .unwrap();
    // about:blank plus the demo tab: no filter means two candidates
    let err = viewer
        .inspect(None)
        .await
        .err()
        .expect("two tabs must be refused");
    assert!(err.to_string().contains("--tab"), "{err}");
    viewer.close().await;
    agent.close().await;
}

fn late() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/late.html");
    format!("file://{}", p.display())
}

#[tokio::test]
async fn attached_check_waits_for_late_rendering_content() {
    // the agent's page has its final url but renders a moment later, like an spa
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent.open(&late(), 0).await.unwrap();
    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let mut page = viewer.inspect(Some("late.html")).await.unwrap();
    let settled = page.settle().await.unwrap();
    let facts = parse_facts("[[fact]]\ntext = \"Order confirmed\"\n").unwrap();
    let verdicts: Vec<_> = run(&mut page, &facts)
        .await
        .0
        .iter()
        .map(|r| r.verdict)
        .collect();
    assert!(settled, "page should go quiet well within the limit");
    assert_eq!(verdicts, vec![Verdict::Yes]);
    viewer.close().await;
    agent.close().await;
}

#[tokio::test]
async fn snapshot_reads_roles_names_values_and_main_region() {
    let agent = agent_browser().await;
    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let mut page = viewer.inspect(Some("demo.html")).await.unwrap();
    let snap = page.snapshot().await.unwrap();
    viewer.close().await;
    agent.close().await;
    assert!(snap.url.contains("demo.html"));
    let name = snap
        .items
        .iter()
        .find(|i| i.role == "textbox" && i.name == "Name")
        .expect("Name field");
    assert_eq!(name.value, "Kamal");
    let row = snap
        .items
        .iter()
        .find(|i| i.role == "StaticText" && i.name == "#2 Kamal")
        .expect("list text");
    assert!(row.in_main, "list sits inside <main>");
    assert!(!row.in_control, "list text is plain page text");
    // the typed value shows up as text inside the textbox; it must be marked
    let typed: Vec<_> = snap
        .items
        .iter()
        .filter(|i| i.role == "StaticText" && i.name == "Kamal")
        .collect();
    assert!(typed.iter().all(|i| i.in_control), "{typed:?}");
    let save = snap
        .items
        .iter()
        .find(|i| i.role == "StaticText" && i.name == "Save");
    // chrome reports the button label as text inside the button
    let save = save.expect("the Save button label is in the tree");
    assert!(save.in_control, "{save:?}");
}

#[tokio::test]
async fn text_behind_ignored_wrappers_still_counts_as_inside_main() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wrapped.html");
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&format!("file://{}", p.display()), 200)
        .await
        .unwrap();
    let viewer = Browser::attach(agent.endpoint(), false).await.unwrap();
    let mut page = viewer.inspect(Some("wrapped.html")).await.unwrap();
    let snap = page.snapshot().await.unwrap();
    viewer.close().await;
    agent.close().await;
    let deep = snap
        .items
        .iter()
        .find(|i| i.role == "StaticText" && i.name == "Deep content")
        .expect("text present");
    assert!(deep.in_main, "{deep:?}");
}
