//! acting on a page for replay: find a target, click, type, select, press, goto.
//!
//! only ever used on a chrome witness launched itself (Browser::open refuses in
//! attach mode). targets resolve through the same accessibility matching as
//! element facts, and must resolve to exactly one element.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::CdpPage;
use super::client::{self, Event};
use super::shape;
use crate::domain::route::{Action, Step, Target};

/// a target that did not resolve to exactly one element
#[derive(Debug)]
pub enum Miss {
    None(String),
    Many(usize, String),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::None(what) => write!(f, "no {what} on the page"),
            Miss::Many(n, what) => write!(
                f,
                "{n} matches for {what}, refusing to pick one; add near = \"...\""
            ),
        }
    }
}

impl std::error::Error for Miss {}

// levels from the element up to the closest ancestor whose text contains `near`
const NEAR_DEPTH: &str = r#"function (near) {
  let d = 0;
  for (let el = this; el; el = el.parentElement, d++) {
    if ((el.innerText || "").includes(near)) return d;
  }
  return -1;
}"#;

// choose an <option> by its visible label and fire the events a person's choice would
const SELECT: &str = r#"function (label) {
  const opt = [...(this.options || [])].find((o) => o.text.trim() === label);
  if (!opt) return false;
  this.value = opt.value;
  this.dispatchEvent(new Event("input", { bubbles: true }));
  this.dispatchEvent(new Event("change", { bubbles: true }));
  return true;
}"#;

const SELECT_ALL: &str =
    "function () { if (typeof this.select === 'function') this.select(); return true; }";

const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

impl CdpPage {
    /// perform one step's action; Ok(settled) once the page has caught up with it
    /// `slow_ms` > 0 pauses before acting, with the target highlighted, so a person can follow
    pub async fn act(&mut self, step: &Step, slow_ms: u64) -> Result<bool> {
        // subscribe first, so a navigation started by the action cannot be missed
        let mut events = self.client.events();
        let node = match &step.target {
            Some(t) => Some(self.resolve(t).await?),
            None => None,
        };
        if slow_ms > 0 {
            self.spotlight(node, slow_ms).await;
        }
        match (&step.action, node) {
            (Action::Goto { url }, _) => return self.goto(url, &mut events).await,
            (Action::Click, Some(n)) => self.click(n).await?,
            (Action::Type { text }, Some(n)) => self.type_text(n, text).await?,
            (Action::Select { option }, Some(n)) => self.select_option(n, option).await?,
            (Action::Press { key }, _) => self.press(key).await?,
            _ => bail!("this action needs a target"),
        }
        self.after_action(&mut events).await
    }

    /// the single element a target names, or Miss
    pub async fn resolve(&self, t: &Target) -> Result<i64> {
        let what = format!("{} {:?}", t.role, t.name);
        let mut ids = Vec::new();
        for node in self.matching(&t.role, &t.name).await? {
            ids.push(
                node["backendDOMNodeId"]
                    .as_i64()
                    .context("target has no dom node")?,
            );
        }
        if let Some(near) = &t.near {
            let mut depths = Vec::new();
            for id in &ids {
                let d = self.on_node(*id, NEAR_DEPTH, vec![json!(near)]).await?;
                depths.push(d.as_i64().context("near check returned no number")?);
            }
            let best = depths.iter().copied().filter(|d| *d >= 0).min();
            ids = match best {
                Some(b) => ids
                    .iter()
                    .zip(&depths)
                    .filter(|(_, d)| **d == b)
                    .map(|(i, _)| *i)
                    .collect(),
                None => vec![],
            };
            let what = format!("{what} near {near:?}");
            return pick(ids, what);
        }
        pick(ids, what)
    }

    async fn on_node(&self, backend: i64, function: &str, args: Vec<Value>) -> Result<Value> {
        let obj = self
            .call(
                "DOM.resolveNode",
                json!({ "backendNodeId": backend, "executionContextId": self.world }),
            )
            .await?;
        let object_id = obj["object"]["objectId"]
            .as_str()
            .context("could not resolve the target")?;
        let args: Vec<Value> = args.into_iter().map(|v| json!({ "value": v })).collect();
        let res = self
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": function, "objectId": object_id, "arguments": args, "returnByValue": true }),
            )
            .await?;
        shape::call_value(&res)
    }

    async fn click(&self, node: i64) -> Result<()> {
        self.call(
            "DOM.scrollIntoViewIfNeeded",
            json!({ "backendNodeId": node }),
        )
        .await?;
        let quads = self
            .call("DOM.getContentQuads", json!({ "backendNodeId": node }))
            .await?;
        let q: Vec<f64> = quads["quads"][0]
            .as_array()
            .context("target has no visible box to click")?
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        if q.len() != 8 {
            bail!("target has no visible box to click");
        }
        // centre of the first box, clicked like a mouse would
        let (x, y) = (
            (q[0] + q[2] + q[4] + q[6]) / 4.0,
            (q[1] + q[3] + q[5] + q[7]) / 4.0,
        );
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
            )
            .await?;
        }
        Ok(())
    }

    async fn type_text(&self, node: i64, text: &str) -> Result<()> {
        self.call("DOM.focus", json!({ "backendNodeId": node }))
            .await?;
        // replace what is there, like select-all then typing
        self.on_node(node, SELECT_ALL, vec![]).await?;
        self.call("Input.insertText", json!({ "text": text }))
            .await?;
        Ok(())
    }

    async fn select_option(&self, node: i64, option: &str) -> Result<()> {
        if !shape::boolean(&self.on_node(node, SELECT, vec![json!(option)]).await?)? {
            return Err(Miss::None(format!("option {option:?}")).into());
        }
        Ok(())
    }

    async fn press(&self, key: &str) -> Result<()> {
        let (code, vk, text) = match key {
            "Enter" => ("Enter", 13, "\r"),
            "Tab" => ("Tab", 9, ""),
            "Escape" => ("Escape", 27, ""),
            other => bail!("press supports Enter, Tab and Escape, not {other:?}"),
        };
        self.call(
            "Input.dispatchKeyEvent",
            json!({ "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "text": text }),
        )
        .await?;
        self.call(
            "Input.dispatchKeyEvent",
            json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk }),
        )
        .await?;
        Ok(())
    }

    async fn goto(&mut self, url: &str, events: &mut broadcast::Receiver<Event>) -> Result<bool> {
        let nav = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = nav["errorText"].as_str().filter(|e| !e.is_empty()) {
            bail!("could not open {url}: {err}");
        }
        let session = self.session.clone();
        tokio::time::timeout(
            LOAD_TIMEOUT,
            client::wait_for(events, "Page.frameStoppedLoading", Some(&session)),
        )
        .await
        .with_context(|| format!("{url} did not finish loading"))??;
        self.refresh_world().await?;
        self.settle().await
    }

    /// wait for whatever the action started: a new page load, or in-page rendering
    async fn after_action(&mut self, events: &mut broadcast::Receiver<Event>) -> Result<bool> {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let (mut started, mut loaded) = (false, false);
        loop {
            match events.try_recv() {
                Ok(e) if e.session.as_deref() == Some(self.session.as_str()) => {
                    match e.method.as_str() {
                        "Page.frameStartedLoading" => started = true,
                        // stopped, not load: in-page navigations (pushState) start and
                        // stop loading but never fire a load event
                        "Page.frameStoppedLoading" if started => loaded = true,
                        _ => {}
                    }
                }
                Ok(_) => {}
                // missed events: assume a load may have started and wait for it
                Err(broadcast::error::TryRecvError::Lagged(_)) => started = true,
                Err(_) => break,
            }
        }
        if started && !loaded {
            let session = self.session.clone();
            tokio::time::timeout(
                LOAD_TIMEOUT,
                client::wait_for(events, "Page.frameStoppedLoading", Some(&session)),
            )
            .await
            .context("the page did not finish loading after the action")??;
        }
        // a navigation destroys our isolated world; make a fresh one every time
        self.refresh_world().await?;
        self.settle().await
    }

    /// new isolated world in the tab's current main frame
    pub async fn refresh_world(&mut self) -> Result<()> {
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frame = tree["frameTree"]["frame"]["id"]
            .as_str()
            .context("tab has no main frame")?
            .to_string();
        let world = self
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame, "worldName": "witness" }),
            )
            .await?;
        self.world = world["executionContextId"]
            .as_i64()
            .context("no isolated world")?;
        Ok(())
    }
}

fn pick(ids: Vec<i64>, what: String) -> Result<i64> {
    match ids.as_slice() {
        [one] => Ok(*one),
        [] => Err(Miss::None(what).into()),
        many => Err(Miss::Many(many.len(), what).into()),
    }
}
