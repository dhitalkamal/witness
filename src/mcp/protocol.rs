//! mcp over stdio: one json-rpc message per line.
//!
//! supports the 2026-07-28 flow (server/discover, version in per-request _meta)
//! and 2025 clients that open with initialize. only tools are offered.

use serde_json::{Value, json};

/// newest first; initialize clients get their own version back when it is listed
pub const SUPPORTED: &[&str] = &["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];

/// the tool side of the server, kept apart so the protocol is testable alone
#[allow(async_fn_in_trait)]
pub trait Tools {
    /// tool definitions for tools/list
    fn list(&self) -> Value;
    /// run a tool; Err only when no such tool exists (a protocol error).
    /// failures inside a tool belong in the returned result with isError.
    async fn call(&self, name: &str, args: &Value) -> Result<Value, String>;
}

/// handle one incoming line; Some(line) is the reply, None for notifications
pub async fn handle<T: Tools>(line: &str, tools: &T) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    // no method: a reply from the client; no id: a notification. neither gets a reply
    let method = msg.get("method")?.as_str().unwrap_or("");
    let id = msg.get("id")?.clone();
    let params = &msg["params"];
    let result = match method {
        "server/discover" => discover(),
        "initialize" => initialize(params),
        "ping" => json!({}),
        "tools/list" => json!({ "resultType": "complete", "tools": tools.list() }),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            match tools.call(name, args).await {
                Ok(r) => r,
                Err(e) => return Some(error(id, -32602, &e)),
            }
        }
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

fn server_info() -> Value {
    json!({ "name": "witness", "version": env!("CARGO_PKG_VERSION") })
}

const INSTRUCTIONS: &str = "witness proves what really happened on a web page. Call check after \
each step of a browser task with facts about what must now be true. Facts from facts_file are \
independent evidence; inline facts are self-written and only show what you yourself expected.";

fn discover() -> Value {
    json!({
        "resultType": "complete",
        "supportedVersions": SUPPORTED,
        "capabilities": { "tools": {} },
        "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
        "instructions": INSTRUCTIONS,
        "ttlMs": 3_600_000,
        "cacheScope": "public",
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or("");
    // initialize belongs to the 2025 line; offer the newest of those when we do not know the asked one
    let version = if SUPPORTED.contains(&asked) {
        asked
    } else {
        "2025-11-25"
    };
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": server_info(),
        "instructions": INSTRUCTIONS,
    })
}

fn error(id: Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fake;

    impl Tools for Fake {
        fn list(&self) -> Value {
            json!([{ "name": "check", "inputSchema": { "type": "object" } }])
        }
        async fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
            if name != "check" {
                return Err(format!("unknown tool {name}"));
            }
            Ok(
                json!({ "content": [{ "type": "text", "text": format!("got {args}") }], "isError": false }),
            )
        }
    }

    async fn reply(line: &str) -> Value {
        let out = handle(line, &Fake).await.expect("a reply");
        assert!(!out.contains('\n'), "replies must be a single line");
        serde_json::from_str(&out).unwrap()
    }

    #[tokio::test]
    async fn discover_lists_versions_tools_and_server_name() {
        let r =
            reply(r#"{"jsonrpc":"2.0","id":"d1","method":"server/discover","params":{}}"#).await;
        assert_eq!(r["id"], "d1");
        let res = &r["result"];
        assert_eq!(res["resultType"], "complete");
        assert_eq!(res["supportedVersions"][0], "2026-07-28");
        assert!(res["capabilities"]["tools"].is_object());
        assert_eq!(
            res["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
            "witness"
        );
        assert!(res["ttlMs"].is_number());
        assert_eq!(res["cacheScope"], "public");
    }

    #[tokio::test]
    async fn initialize_echoes_a_supported_version_or_offers_the_newest_2025_one() {
        let r = reply(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).await;
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        assert_eq!(r["result"]["serverInfo"]["name"], "witness");
        let r = reply(r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#).await;
        assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    }

    #[tokio::test]
    async fn replies_from_the_client_get_no_reply() {
        // a client answering a server request: has an id but no method
        assert!(
            handle(r#"{"jsonrpc":"2.0","id":9,"result":{}}"#, &Fake)
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn notifications_get_no_reply() {
        assert!(
            handle(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &Fake
            )
            .await
            .is_none()
        );
    }

    #[tokio::test]
    async fn tools_list_and_call_pass_through() {
        let r = reply(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#).await;
        assert_eq!(r["result"]["tools"][0]["name"], "check");
        let r = reply(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"check","arguments":{"a":1}}}"#).await;
        assert_eq!(r["result"]["content"][0]["text"], r#"got {"a":1}"#);
    }

    #[tokio::test]
    async fn unknown_tool_is_a_protocol_error() {
        let r = reply(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#).await;
        assert_eq!(r["error"]["code"], -32602);
        assert!(r["error"]["message"].as_str().unwrap().contains("nope"));
    }

    #[tokio::test]
    async fn unknown_method_bad_json_and_ping() {
        let r = reply(r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#).await;
        assert_eq!(r["error"]["code"], -32601);
        let r = reply("{not json").await;
        assert_eq!(r["error"]["code"], -32700);
        assert!(r["id"].is_null());
        let r = reply(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#).await;
        assert!(r["result"].is_object());
    }
}
