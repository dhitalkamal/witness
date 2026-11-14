//! rules for attaching to a chrome witness did not start: which addresses are
//! allowed, how to find the browser websocket, and which tab to read.

use anyhow::{Context, Result, bail};

const LOOPBACK: &[&str] = &["127.0.0.1", "localhost", "[::1]"];

/// where the user said the browser is
#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    /// http://host:port: ask /json/version for the websocket url
    Http { host_port: String },
    /// ws://host:port/devtools/browser/<id>: use as is
    Ws(String),
}

/// parse --cdp; only loopback hosts are accepted because cdp traffic is unencrypted
pub fn parse_endpoint(addr: &str) -> Result<Endpoint> {
    let (scheme, rest) = addr.split_once("://").context(
        "--cdp needs a scheme: http://127.0.0.1:PORT or ws://127.0.0.1:PORT/devtools/browser/ID",
    )?;
    if scheme != "http" && scheme != "ws" {
        bail!("--cdp scheme must be http or ws, got {scheme}");
    }
    let (host_port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // split host from port, keeping [::1] intact
    let (host, port) = host_port.rsplit_once(':').context("--cdp needs a port")?;
    if port.parse::<u16>().is_err() {
        bail!("--cdp port is not a number: {port}");
    }
    // exact match: "localhost.evil.com" or "127.0.0.1.nip.io" must not pass
    if !LOOPBACK.contains(&host) {
        bail!(
            "--cdp only accepts loopback hosts (127.0.0.1, localhost, [::1]); cdp traffic is unencrypted, got {host}"
        );
    }
    match scheme {
        "http" if path.is_empty() || path == "/" => Ok(Endpoint::Http {
            host_port: host_port.to_string(),
        }),
        "http" => bail!("--cdp http address should be just http://HOST:PORT"),
        _ if path.starts_with("/devtools/browser/") => Ok(Endpoint::Ws(addr.to_string())),
        _ => bail!("--cdp ws address must point at /devtools/browser/ID"),
    }
}

/// browser websocket for --cdp: used as given, or discovered over http
pub async fn resolve_ws(addr: &str) -> Result<String> {
    let ws = match parse_endpoint(addr)? {
        Endpoint::Ws(url) => url,
        Endpoint::Http { host_port } => {
            ws_from_version_json(&http_get(&host_port, "/json/version").await?)?
        }
    };
    // chrome chooses the host in its answer; hold it to the same loopback rule
    parse_endpoint(&ws).context("browser answered with a non-loopback websocket")?;
    Ok(ws)
}

/// tiny http GET, enough for chrome's /json endpoints; avoids an http client dependency
async fn http_get(host_port: &str, path: &str) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let io = async {
        let mut stream = tokio::net::TcpStream::connect(host_port).await?;
        // chrome's devtools server drops http/1.0 requests without answering
        let req = format!("GET {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).await?;
        // chrome keeps the socket open, so read the headers, then exactly Content-Length bytes
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(done) = complete_response(&buf) {
                buf.truncate(done);
                break;
            }
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Ok::<_, std::io::Error>(buf)
    };
    let buf = tokio::time::timeout(std::time::Duration::from_secs(10), io)
        .await
        .with_context(|| format!("no answer from {host_port}"))?
        .with_context(|| format!("could not reach chrome at {host_port}"))?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .context("malformed http answer")?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        bail!(
            "{host_port}{path} answered: {}",
            head.lines().next().unwrap_or("")
        );
    }
    Ok(body.to_string())
}

/// byte length of a full response once headers and the Content-Length body are in
fn complete_response(buf: &[u8]) -> Option<usize> {
    let end = buf.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())?;
    (buf.len() >= end + len).then_some(end + len)
}

/// webSocketDebuggerUrl from the body of GET /json/version
pub fn ws_from_version_json(body: &str) -> Result<String> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("/json/version did not return json")?;
    v["webSocketDebuggerUrl"]
        .as_str()
        .map(String::from)
        .context("/json/version has no webSocketDebuggerUrl")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: String,
    pub url: String,
}

/// the one page tab to read: the only tab, or the only one whose url contains `filter`
pub fn choose_tab<'a>(tabs: &'a [Tab], filter: Option<&str>) -> Result<&'a Tab> {
    let hits: Vec<&Tab> = tabs
        .iter()
        .filter(|t| filter.is_none_or(|f| t.url.contains(f)))
        .collect();
    let list = || {
        tabs.iter()
            .map(|t| format!("  {}", t.url))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match (hits.as_slice(), filter) {
        ([one], _) => Ok(one),
        ([], None) => bail!("the browser has no open tabs"),
        ([], Some(f)) => bail!("no tab url contains {f:?}; open tabs:\n{}", list()),
        (many, None) => bail!(
            "{} tabs are open, pick one with --tab <part of its url>:\n{}",
            many.len(),
            list()
        ),
        (many, Some(f)) => bail!(
            "{} tabs match {f:?}, make --tab more specific:\n{}",
            many.len(),
            list()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_http_and_ws_addresses_parse() {
        assert_eq!(
            parse_endpoint("http://127.0.0.1:9222").unwrap(),
            Endpoint::Http {
                host_port: "127.0.0.1:9222".into()
            }
        );
        assert_eq!(
            parse_endpoint("http://localhost:9222/").unwrap(),
            Endpoint::Http {
                host_port: "localhost:9222".into()
            }
        );
        let ws = "ws://[::1]:9222/devtools/browser/abc";
        assert_eq!(parse_endpoint(ws).unwrap(), Endpoint::Ws(ws.into()));
    }

    #[test]
    fn remote_and_lookalike_hosts_are_refused() {
        for bad in [
            "http://192.168.1.5:9222",
            "ws://example.com:9222/devtools/browser/x",
            "http://localhost.evil.com:9222",
            "http://127.0.0.1.nip.io:9222",
        ] {
            let err = parse_endpoint(bad).unwrap_err();
            assert!(err.to_string().contains("loopback"), "{bad}: {err}");
        }
    }

    #[test]
    fn malformed_addresses_are_errors() {
        for bad in [
            "",
            "127.0.0.1:9222",
            "ftp://127.0.0.1:9222",
            "http://127.0.0.1",
        ] {
            assert!(parse_endpoint(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn response_is_complete_only_after_content_length_bytes() {
        let head = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n";
        assert_eq!(complete_response(head), None);
        let mut full = head.to_vec();
        full.extend_from_slice(b"hello extra");
        assert_eq!(complete_response(&full), Some(head.len() + 5));
        assert_eq!(complete_response(b"HTTP/1.1 200 OK\r\n"), None);
    }

    #[test]
    fn version_json_gives_the_browser_websocket() {
        let body = r#"{"Browser":"HeadlessChrome/140","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/x"}"#;
        assert_eq!(
            ws_from_version_json(body).unwrap(),
            "ws://127.0.0.1:9222/devtools/browser/x"
        );
        assert!(ws_from_version_json("{}").is_err());
    }

    fn tabs() -> Vec<Tab> {
        vec![
            Tab {
                id: "1".into(),
                url: "https://www.saucedemo.com/cart.html".into(),
            },
            Tab {
                id: "2".into(),
                url: "https://news.ycombinator.com/".into(),
            },
        ]
    }

    #[test]
    fn filter_picks_the_single_matching_tab() {
        assert_eq!(choose_tab(&tabs(), Some("saucedemo")).unwrap().id, "1");
    }

    #[test]
    fn no_filter_works_only_with_one_tab() {
        let one = vec![tabs().remove(0)];
        assert_eq!(choose_tab(&one, None).unwrap().id, "1");
        let err = choose_tab(&tabs(), None).unwrap_err().to_string();
        assert!(
            err.contains("2 tabs") && err.contains("news.ycombinator.com"),
            "{err}"
        );
    }

    #[test]
    fn no_match_and_ambiguous_match_are_errors() {
        assert!(choose_tab(&tabs(), Some("github")).is_err());
        let err = choose_tab(&tabs(), Some("https")).unwrap_err().to_string();
        assert!(err.contains("--tab"), "{err}");
        assert!(choose_tab(&[], None).is_err());
    }
}
