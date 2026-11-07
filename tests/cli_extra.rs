//! cli warnings that must be visible, not only buried in the receipt.

use std::path::Path;
use std::process::Command;

fn fixture(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", p.display())
}

#[test]
fn a_page_that_never_settles_is_flagged_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let facts = dir.path().join("facts.toml");
    std::fs::write(&facts, "[[fact]]\ntext = \"Live prices\"\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_witness"))
        .current_dir(dir.path())
        .args([
            "check",
            facts.to_str().unwrap(),
            "--url",
            &fixture("busy.html"),
            "--settle-ms",
            "0",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    // the fact itself holds; the warning says the page was a moving target
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("still changing"), "{stderr}");
}
