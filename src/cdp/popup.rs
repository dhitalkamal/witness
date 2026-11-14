//! notices native popups in a tab witness only reads. while a popup is open
//! chrome freezes the tab and every call to it hangs, so a check that sees one
//! stops and reports unknown. this never answers a popup: in attach mode it
//! belongs to the agent, and check only observes.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::client::Client;

/// how long an attached tab gets to answer before it counts as frozen
pub const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// a read could not happen because the tab is blocked by a popup
#[derive(Debug)]
pub struct Blocked(pub String);

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Blocked {}

impl Blocked {
    /// a frozen tab whose popup witness could not see open (it was there before
    /// witness attached, and chrome does not report those)
    pub fn unanswered() -> Blocked {
        Blocked(format!(
            "the tab did not answer within {}s: it may be showing a native popup (alert, confirm) or be frozen; check does not answer popups",
            ANSWER_WITHIN.as_secs()
        ))
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// shared view of whether a popup is open; clones watch the same tab
#[derive(Clone)]
pub struct PopupSentinel {
    rx: watch::Receiver<Option<String>>,
    _task: Arc<AbortOnDrop>,
}

impl PopupSentinel {
    /// start listening; the tab's Page domain must be enabled for events to arrive
    pub fn start(client: &Arc<Client>, session: &str) -> PopupSentinel {
        let mut events = client.events();
        let session = session.to_string();
        let (tx, rx) = watch::channel(None);
        let task = tokio::spawn(async move {
            loop {
                let e = match events.recv().await {
                    Ok(e) => e,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                if e.session.as_deref() != Some(session.as_str()) {
                    continue;
                }
                match e.method.as_str() {
                    "Page.javascriptDialogOpening" => {
                        let kind = e.params["type"].as_str().unwrap_or("popup");
                        let message = e.params["message"].as_str().unwrap_or("");
                        let _ = tx.send(Some(format!(
                            "the page is showing a popup ({kind}) that says {message:?}; check does not answer popups"
                        )));
                    }
                    "Page.javascriptDialogClosed" => {
                        let _ = tx.send(None);
                    }
                    _ => {}
                }
            }
        });
        PopupSentinel {
            rx,
            _task: Arc::new(AbortOnDrop(task)),
        }
    }

    /// resolves once a popup is open, with a description for the receipt
    pub async fn opened(&mut self) -> Blocked {
        match self.rx.wait_for(Option::is_some).await {
            Ok(v) => Blocked(v.clone().unwrap_or_default()),
            // listener gone (socket closed): never resolve, the call itself fails
            Err(_) => std::future::pending().await,
        }
    }
}
