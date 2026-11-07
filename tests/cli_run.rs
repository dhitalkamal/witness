//! `witness run` end to end: exit codes, input sources, and no secret in any output.

use std::path::{Path, PathBuf};
use std::process::Command;

fn shop() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop.html");
    format!("file://{}", p.display())
}

fn route_file(dir: &Path, expect_cart: &str) -> PathBuf {
    let body = format!(
        r#"name = "order"
start = "{}"
allow_hosts = ["file"]
[inputs]
name = {{}}
pin = {{ secret = true }}

[[step]]
do = "click"
target = {{ role = "button", name = "Add to cart", near = "Backpack" }}
expect = [ {{ element = {{ role = "button", name = "{expect_cart}" }} }} ]

[[step]]
do = "type"
target = {{ role = "textbox", name = "Pin" }}
text = "{{pin}}"

[[step]]
do = "type"
target = {{ role = "textbox", name = "Name" }}
text = "{{name}}"
expect = [ {{ field = "Name", value = "{{name}}" }} ]
"#,
        shop()
    );
    let p = dir.join("route.toml");
    std::fs::write(&p, body).unwrap();
    p
}

fn witness(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_witness"))
        .current_dir(dir)
        .env("TEST_PIN", "9931-top-secret")
        .args(args)
        .output()
        .unwrap()
}

fn all_output(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn passing_route_exits_0_and_never_prints_the_secret() {
    let dir = tempfile::tempdir().unwrap();
    let r = route_file(dir.path(), "Cart, 1 items");
    let out = witness(
        dir.path(),
        &[
            "run",
            r.to_str().unwrap(),
            "--input",
            "name=Kamal",
            "--input-env",
            "pin=TEST_PIN",
        ],
    );
    let text = all_output(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(!text.contains("9931-top-secret"), "{text}");
    assert!(
        text.contains("***"),
        "the typed secret shows as ***: {text}"
    );
    let receipts: Vec<_> = std::fs::read_dir(dir.path().join(".witness/receipts"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(receipts.len(), 1);
    assert!(
        !std::fs::read_to_string(receipts[0].path())
            .unwrap()
            .contains("9931-top-secret")
    );
}

#[test]
fn failing_step_exits_1_and_names_the_step() {
    let dir = tempfile::tempdir().unwrap();
    let r = route_file(dir.path(), "Cart, 5 items");
    let out = witness(
        dir.path(),
        &[
            "run",
            r.to_str().unwrap(),
            "--input",
            "name=Kamal",
            "--input-env",
            "pin=TEST_PIN",
        ],
    );
    let text = all_output(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("step 1"), "{text}");
}

#[test]
fn a_secret_on_the_command_line_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let r = route_file(dir.path(), "Cart, 1 items");
    let out = witness(
        dir.path(),
        &[
            "run",
            r.to_str().unwrap(),
            "--input",
            "name=Kamal",
            "--input",
            "pin=1234",
        ],
    );
    let text = all_output(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("--input-env"), "{text}");
}

#[test]
fn a_missing_environment_variable_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let r = route_file(dir.path(), "Cart, 1 items");
    let out = witness(
        dir.path(),
        &[
            "run",
            r.to_str().unwrap(),
            "--input",
            "name=Kamal",
            "--input-env",
            "pin=NOT_SET_ANYWHERE",
        ],
    );
    let text = all_output(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("NOT_SET_ANYWHERE"), "{text}");
}

#[test]
fn show_with_a_headless_shell_says_why_it_cannot() {
    let shell = witness::cdp::launcher::default_candidates()
        .into_iter()
        .find(|p| p.is_file() && p.to_string_lossy().contains("headless-shell"));
    let Some(shell) = shell else {
        eprintln!("no chrome-headless-shell installed; nothing to check");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let r = route_file(dir.path(), "Cart, 1 items");
    let out = witness(
        dir.path(),
        &[
            "run",
            r.to_str().unwrap(),
            "--show",
            "--chrome",
            shell.to_str().unwrap(),
            "--input",
            "name=Kamal",
            "--input-env",
            "pin=TEST_PIN",
        ],
    );
    let text = all_output(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("cannot show a window"), "{text}");
}
