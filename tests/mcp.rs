//! `witness mcp` end to end: an agent's view of the check tool over stdio.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};
use witness::cdp::{Browser, LaunchOptions};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(receipts: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_witness"))
            .args(["mcp", "--receipts", receipts.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut m = Mcp {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = m.request("initialize", json!({ "protocolVersion": "2025-11-25" }));
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        m.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        m
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        // every stdout line must be a valid mcp message
        let v: Value =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad line {line:?}: {e}"));
        assert_eq!(v["id"], id);
        v
    }

    fn check(&mut self, args: Value) -> Value {
        self.request("tools/call", json!({ "name": "check", "arguments": args }))["result"].clone()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn demo(query: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.html");
    format!("file://{}{query}", p.display())
}

const FACTS: &str =
    "[[fact]]\ntext = \"Saved\"\n[[fact]]\nelement = { role = \"listitem\", name = \"#1 Jane\" }\n";

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

#[tokio::test(flavor = "multi_thread")]
async fn check_tool_reports_independent_and_self_written_facts() {
    let agent = Browser::launch(LaunchOptions::default()).await.unwrap();
    agent
        .open(&demo("?name=Jane&bug=wrong-record"), 300)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut mcp = Mcp::start(&dir.path().join("receipts"));

    let tools = mcp.request("tools/list", json!({}));
    assert_eq!(tools["result"]["tools"][0]["name"], "check");

    let facts_file = write(dir.path(), "task.toml", FACTS);
    let r =
        mcp.check(json!({ "cdp": agent.endpoint(), "tab": "demo.html", "facts_file": facts_file }));
    assert_eq!(r["isError"], false, "{r}");
    let s = &r["structuredContent"];
    assert_eq!(s["verdict"], "no");
    assert_eq!(s["facts_source"], "independent");
    assert_eq!(s["page_settled"], true);
    assert_eq!(s["page_changed"], false);
    assert_eq!(s["facts"][1]["verdict"], "no");
    let receipt: Value =
        serde_json::from_str(&std::fs::read_to_string(s["receipt"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(receipt["facts_source"], "independent");
    assert_eq!(receipt["mode"], "attach");

    let r = mcp.check(json!({ "cdp": agent.endpoint(), "tab": "demo.html", "facts": "[[fact]]\ntext = \"Saved\"\n" }));
    assert_eq!(r["structuredContent"]["verdict"], "yes");
    assert_eq!(r["structuredContent"]["facts_source"], "self-written");
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("self-written"));
    // fact values keep their case; only the verdict word is lowercase
    assert!(text.contains("\"Saved\""), "{text}");

    // the agent's browser is untouched
    assert!(
        agent
            .tabs()
            .await
            .unwrap()
            .iter()
            .any(|t| t.url.contains("bug=wrong-record"))
    );
    agent.close().await;
}

#[test]
fn facts_file_errors_never_echo_file_content() {
    let dir = tempfile::tempdir().unwrap();
    let mut mcp = Mcp::start(&dir.path().join("receipts"));
    // unquoted value: the parse error lands on the secret line itself, as with a real key file
    let secret = write(dir.path(), "notes.toml", "api_key = SECRET-123\n");
    let r = mcp.check(json!({ "cdp": "http://127.0.0.1:9", "facts_file": secret }));
    assert_eq!(r["isError"], true);
    assert!(!r.to_string().contains("SECRET-123"), "{r}");

    let not_toml = write(dir.path(), "id_rsa", "[[fact]]\ntext = \"x\"\n");
    let r = mcp.check(json!({ "cdp": "http://127.0.0.1:9", "facts_file": not_toml }));
    assert_eq!(r["isError"], true);
    assert!(
        r["content"][0]["text"].as_str().unwrap().contains(".toml"),
        "{r}"
    );
}

#[test]
fn bad_arguments_are_tool_errors_the_agent_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut mcp = Mcp::start(&dir.path().join("receipts"));
    let f = write(dir.path(), "task.toml", FACTS);
    for args in [
        json!({ "cdp": "http://127.0.0.1:9" }),
        json!({ "cdp": "http://127.0.0.1:9", "facts": FACTS, "facts_file": f }),
        json!({ "facts": FACTS }),
        json!({ "cdp": "http://10.0.0.5:9222", "facts": FACTS }),
    ] {
        let r = mcp.check(args.clone());
        assert_eq!(r["isError"], true, "{args} -> {r}");
        assert!(!r["content"][0]["text"].as_str().unwrap().is_empty());
    }
}

#[test]
fn invalid_utf8_gets_an_error_reply_and_the_server_keeps_going() {
    let dir = tempfile::tempdir().unwrap();
    let mut mcp = Mcp::start(&dir.path().join("receipts"));
    mcp.stdin.write_all(&[0xff, 0xfe, b'\n']).unwrap();
    mcp.stdin.flush().unwrap();
    let mut line = String::new();
    mcp.stdout.read_line(&mut line).unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["error"]["code"], -32700, "{line}");
    let pong = mcp.request("ping", json!({}));
    assert!(pong["result"].is_object());
}
