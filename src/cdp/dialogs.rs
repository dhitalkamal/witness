//! answers native popups (alert, confirm, prompt, leave-page warning) in a tab
//! witness drives. chrome blocks the page and any pending input call until a
//! popup is answered, so this runs beside the steps for the life of the tab
//! instead of after an action returns. what to answer is decided by
//! route::decide; this file only listens and replies.

use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use super::CdpPage;
use crate::domain::route::{Answer, DialogPlan, Popup, decide};

#[derive(Default)]
struct State {
    plan: Option<DialogPlan>,
    seen: Vec<Popup>,
}

pub struct DialogWatch {
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

impl DialogWatch {
    /// start before navigating, so a popup shown while a page loads is answered too
    pub fn start(page: &CdpPage) -> DialogWatch {
        let mut events = page.client.events();
        let client = page.client.clone();
        let session = page.session.clone();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let e = match events.recv().await {
                    Ok(e) => e,
                    // a missed popup would leave chrome blocked until a call times out;
                    // the step then reads unknown, never a pass
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                if e.method != "Page.javascriptDialogOpening"
                    || e.session.as_deref() != Some(session.as_str())
                {
                    continue;
                }
                let kind = e.params["type"].as_str().unwrap_or("popup");
                let message = e.params["message"].as_str().unwrap_or("");
                let (popup, text) = {
                    let mut s = shared.lock().unwrap_or_else(|p| p.into_inner());
                    let (popup, text) = decide(&mut s.plan, kind, message);
                    s.seen.push(popup.clone());
                    (popup, text)
                };
                let mut params = json!({ "accept": popup.answer == Answer::Accept });
                if let Some(text) = text {
                    params["promptText"] = json!(text);
                }
                // a failed reply shows up as the step's own call timing out
                let _ = client
                    .call("Page.handleJavaScriptDialog", params, Some(&session))
                    .await;
            }
        });
        DialogWatch { state, task }
    }

    /// the popup the next action should open, if any
    pub fn expect(&self, plan: Option<DialogPlan>) {
        self.lock().plan = plan;
    }

    /// true once a popup this step did not declare has opened: the step already fails
    pub fn went_wrong(&self) -> bool {
        self.lock().seen.iter().any(|p| !p.matched)
    }

    /// popups seen since the last take; an unused plan is dropped
    pub fn take(&self) -> Vec<Popup> {
        let mut s = self.lock();
        s.plan = None;
        std::mem::take(&mut s.seen)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for DialogWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}
