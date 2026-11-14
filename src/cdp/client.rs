//! minimal cdp client: json messages over one websocket.
//!
//! calls carry an id and wait for the matching response; everything without
//! an id is an event and goes to a broadcast channel. flat sessions: each
//! message may carry a sessionId for the tab it targets.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub params: Value,
    pub session: Option<String>,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct Client {
    next_id: AtomicU64,
    pending: Pending,
    outbox: mpsc::UnboundedSender<Message>,
    events: broadcast::Sender<Event>,
    /// set by the reader when the socket ends, so later calls fail at once
    closed: Arc<AtomicBool>,
    /// ids of calls whose request and answer carry secrets (cookies); -v does not print them
    quiet: Arc<std::sync::Mutex<HashSet<u64>>>,
    verbose: bool,
}

fn short(s: &str) -> &str {
    let end = s.char_indices().nth(300).map_or(s.len(), |(i, _)| i);
    &s[..end]
}

impl Client {
    pub async fn connect(ws_url: &str, verbose: bool) -> Result<Client> {
        let (stream, _) = connect_async(ws_url)
            .await
            .with_context(|| format!("connecting to {ws_url}"))?;
        let (mut sink, mut source) = stream.split();
        let (outbox, mut outgoing) = mpsc::unbounded_channel::<Message>();
        tokio::spawn(async move {
            while let Some(msg) = outgoing.recv().await {
                if sink.send(msg).await.is_err() {
                    break;
                }
            }
        });

        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (events, _) = broadcast::channel(1024);
        let closed = Arc::new(AtomicBool::new(false));
        let quiet: Arc<std::sync::Mutex<HashSet<u64>>> = Arc::default();
        let (reader_pending, reader_events, reader_closed, reader_quiet) = (
            pending.clone(),
            events.clone(),
            closed.clone(),
            quiet.clone(),
        );
        tokio::spawn(async move {
            while let Some(Ok(msg)) = source.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if verbose {
                    let id = v.get("id").and_then(Value::as_u64);
                    let hidden = id.is_some_and(|id| {
                        reader_quiet
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .remove(&id)
                    });
                    match hidden {
                        true => eprintln!(
                            "cdp <- (answer to call {} hidden: holds secrets)",
                            id.unwrap_or(0)
                        ),
                        false => eprintln!("cdp <- {}", short(&text)),
                    }
                }
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if let Some(tx) = reader_pending.lock().await.remove(&id) {
                        let res = match v.get("error") {
                            Some(e) => Err(e
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("cdp error")
                                .to_string()),
                            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                        };
                        let _ = tx.send(res);
                    }
                } else if let Some(method) = v.get("method").and_then(Value::as_str) {
                    let _ = reader_events.send(Event {
                        method: method.to_string(),
                        params: v.get("params").cloned().unwrap_or(Value::Null),
                        session: v.get("sessionId").and_then(Value::as_str).map(String::from),
                    });
                }
            }
            // socket closed: flag first, then drop the senders, which wakes every
            // waiting call with an error. call() re-checks the flag after inserting.
            reader_closed.store(true, Ordering::SeqCst);
            reader_pending.lock().await.clear();
        });

        Ok(Client {
            next_id: AtomicU64::new(1),
            pending,
            outbox,
            events,
            closed,
            quiet,
            verbose,
        })
    }

    /// subscribe before triggering the action whose event you need, or it can be missed
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.send(method, params, session, false).await
    }

    /// a call whose request or answer holds secrets: -v logs only that it happened
    pub async fn call_quiet(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value> {
        self.send(method, params, session, true).await
    }

    async fn send(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        quiet: bool,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if quiet && self.verbose {
            self.quiet
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(id);
        }
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        // checked after inserting: if the reader closed in between, its clear may
        // have run before our insert and nothing would ever answer
        if self.closed.load(Ordering::SeqCst) {
            self.pending.lock().await.remove(&id);
            bail!("{method}: connection closed");
        }
        let text = msg.to_string();
        if self.verbose {
            match quiet {
                true => eprintln!("cdp -> {method} (call {id}, params hidden: hold secrets)"),
                false => eprintln!("cdp -> {}", short(&text)),
            }
        }
        self.outbox
            .send(Message::Text(text))
            .map_err(|_| anyhow!("{method}: connection closed"))?;
        let Ok(answer) = tokio::time::timeout(CALL_TIMEOUT, rx).await else {
            self.pending.lock().await.remove(&id);
            bail!("{method}: no answer in {}s", CALL_TIMEOUT.as_secs());
        };
        let res = answer.map_err(|_| anyhow!("{method}: connection closed"))?;
        res.map_err(|e| anyhow!("{method}: {e}"))
    }
}

/// wait for `method` on `session`. a dropped connection or missed events are
/// errors: treating either as "it happened" would check a half-loaded page.
pub async fn wait_for(
    events: &mut broadcast::Receiver<Event>,
    method: &str,
    session: Option<&str>,
) -> Result<Event> {
    loop {
        match events.recv().await {
            Ok(ev) if ev.method == method && ev.session.as_deref() == session => return Ok(ev),
            Ok(_) => {}
            Err(broadcast::error::RecvError::Closed) => {
                bail!("connection closed while waiting for {method}")
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                bail!(
                    "missed {n} browser events while waiting for {method}; cannot tell whether it happened"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn ev(method: &str, session: &str) -> Event {
        Event {
            method: method.into(),
            params: Value::Null,
            session: Some(session.into()),
        }
    }

    #[tokio::test]
    async fn waits_for_the_right_method_on_the_right_session() {
        let (tx, mut rx) = broadcast::channel(16);
        tx.send(ev("Page.loadEventFired", "other")).unwrap();
        tx.send(ev("Page.domContentEventFired", "mine")).unwrap();
        tx.send(ev("Page.loadEventFired", "mine")).unwrap();
        let got = wait_for(&mut rx, "Page.loadEventFired", Some("mine"))
            .await
            .unwrap();
        assert_eq!(got.session.as_deref(), Some("mine"));
    }

    #[tokio::test]
    async fn closed_connection_is_an_error_not_a_load() {
        let (tx, mut rx) = broadcast::channel::<Event>(16);
        drop(tx);
        let err = wait_for(&mut rx, "Page.loadEventFired", Some("mine"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("closed"), "{err}");
    }

    #[tokio::test]
    async fn missed_events_are_an_error_not_a_load() {
        let (tx, mut rx) = broadcast::channel(1);
        tx.send(ev("Page.frameNavigated", "mine")).unwrap();
        tx.send(ev("Page.frameNavigated", "mine")).unwrap();
        let err = wait_for(&mut rx, "Page.loadEventFired", Some("mine"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("missed"), "{err}");
    }

    #[tokio::test]
    async fn calls_fail_fast_once_the_socket_is_gone() {
        // a server that accepts the websocket and hangs up straight away
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            drop(ws);
        });
        let client = Client::connect(&format!("ws://{addr}"), false)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let started = Instant::now();
        let err = client
            .call("Browser.getVersion", json!({}), None)
            .await
            .unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "took {:?}: {err}",
            started.elapsed()
        );
        assert!(err.to_string().contains("closed"), "{err}");
    }
}
