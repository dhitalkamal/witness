//! minimal cdp client: json messages over one websocket.
//!
//! calls carry an id and wait for the matching response; everything without
//! an id is an event and goes to a broadcast channel. flat sessions: each
//! message may carry a sessionId for the tab it targets.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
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
        let (reader_pending, reader_events) = (pending.clone(), events.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = source.next().await {
                let Message::Text(text) = msg else { continue };
                if verbose {
                    eprintln!("cdp <- {}", short(&text));
                }
                let Ok(v) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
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
            // socket closed: dropping the senders wakes every waiting call with an error
            reader_pending.lock().await.clear();
        });

        Ok(Client {
            next_id: AtomicU64::new(1),
            pending,
            outbox,
            events,
            verbose,
        })
    }

    /// subscribe before triggering the action whose event you need, or it can be missed
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let text = msg.to_string();
        if self.verbose {
            eprintln!("cdp -> {}", short(&text));
        }
        self.outbox
            .send(Message::Text(text))
            .map_err(|_| anyhow!("{method}: connection closed"))?;
        let res = tokio::time::timeout(CALL_TIMEOUT, rx)
            .await
            .with_context(|| format!("{method}: no answer in {}s", CALL_TIMEOUT.as_secs()))?
            .map_err(|_| anyhow!("{method}: connection closed"))?;
        res.map_err(|e| anyhow!("{method}: {e}"))
    }
}
