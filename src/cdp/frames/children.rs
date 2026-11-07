//! sessions of frames from other sites, kept current from chrome's events

use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::cdp::client::Client;

/// a frame from another site, running in its own session
#[derive(Debug, Clone)]
struct Child {
    session: String,
    parent: String,
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// sessions of out-of-process frames under one tab, kept current from events
#[derive(Clone)]
pub(in crate::cdp) struct Children {
    known: Arc<Mutex<Vec<Child>>>,
    _task: Arc<AbortOnDrop>,
}

impl Children {
    /// listen, then ask chrome to attach every cross-site frame (and theirs)
    pub(in crate::cdp) async fn start(client: &Arc<Client>, session: &str) -> Result<Children> {
        let known: Arc<Mutex<Vec<Child>>> = Arc::default();
        let mut events = client.events();
        let (shared, c) = (known.clone(), client.clone());
        let task = tokio::spawn(async move {
            loop {
                let e = match events.recv().await {
                    Ok(e) => e,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                let parent = e.session.clone().unwrap_or_default();
                match e.method.as_str() {
                    "Target.attachedToTarget" if e.params["targetInfo"]["type"] == "iframe" => {
                        let Some(child) = e.params["sessionId"].as_str() else {
                            continue;
                        };
                        let child = child.to_string();
                        lock(&shared).push(Child {
                            session: child.clone(),
                            parent,
                        });
                        // frames inside this frame, from yet another site
                        let _ = c
                            .call("Target.setAutoAttach", auto_attach(), Some(&child))
                            .await;
                    }
                    "Target.detachedFromTarget" => {
                        let gone = e.params["sessionId"].as_str().unwrap_or_default();
                        lock(&shared).retain(|ch| ch.session != gone);
                    }
                    _ => {}
                }
            }
        });
        client
            .call("Target.setAutoAttach", auto_attach(), Some(session))
            .await?;
        Ok(Children {
            known,
            _task: Arc::new(AbortOnDrop(task)),
        })
    }

    pub(in crate::cdp) fn under(&self, parent: &str) -> Vec<String> {
        lock(&self.known)
            .iter()
            .filter(|c| c.parent == parent)
            .map(|c| c.session.clone())
            .collect()
    }
}

fn auto_attach() -> Value {
    json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
