//! the real check::Page: one tab, read through cdp.
//!
//! text lookups run in an isolated javascript world, so page scripts cannot
//! patch the functions we call. roles, names and field values come from
//! chrome's accessibility tree in the browser process, out of the page's reach.

use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::client::Client;
use super::frames::{Frame, Node};
use super::shape;
use crate::check::element::Found;
use crate::check::{Lookup, Page};
use crate::domain::suggest::FIELD_ROLES;

// deepest element whose rendered text contains the needle. innerText skips
// display:none and visibility:hidden content, so hidden text does not count.
const FIND_TEXT: &str = r#"function (needle) {
  const root = document.body || document.documentElement;
  if (!root || !root.innerText.includes(needle)) return null;
  let el = root;
  for (;;) {
    let next = null;
    for (const child of el.children) {
      if (child.innerText && child.innerText.includes(needle)) { next = child; break; }
    }
    if (!next) break;
    el = next;
  }
  return el.innerText.slice(0, 400);
}"#;

// single-page apps change the url first and render a moment later, so an agent
// that checks right after a click can see the previous page. wait until the dom
// has had no changes for QUIET_MS, giving up after SETTLE_MAX_MS. runs in our
// isolated world, so page scripts cannot fake the quiet.
const QUIET_MS: u64 = 300;
const SETTLE_MAX_MS: u64 = 5000;
const SETTLE: &str = r#"function (quietMs, maxMs) {
  return new Promise((resolve) => {
    let quiet;
    const finish = (ok) => { observer.disconnect(); clearTimeout(quiet); clearTimeout(cap); resolve(ok); };
    const observer = new MutationObserver(() => {
      clearTimeout(quiet);
      quiet = setTimeout(() => finish(true), quietMs);
    });
    observer.observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
    quiet = setTimeout(() => finish(true), quietMs);
    const cap = setTimeout(() => finish(false), maxMs);
  });
}"#;

const INNER_TEXT: &str =
    "function () { return (this.innerText || this.textContent || '').trim(); }";

pub struct CdpPage {
    pub(super) client: Arc<Client>,
    pub(super) session: String,
    pub(super) world: i64,
    /// notices popups, which freeze the tab; see popup.rs
    pub(super) popup: super::popup::PopupSentinel,
    /// sessions of frames from other sites; see frames.rs
    pub(super) children: super::frames::Children,
    /// our worlds in child frames, dropped whenever the page may have changed
    pub(super) worlds: super::frames::Worlds,
}

impl CdpPage {
    /// a handle that resolves when a popup opens in this tab
    pub fn popups(&self) -> super::popup::PopupSentinel {
        self.popup.clone()
    }

    pub(super) async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.client.call(method, params, Some(&self.session)).await
    }

    async fn root_node(&self) -> Result<i64> {
        let doc = self.call("DOM.getDocument", json!({ "depth": 0 })).await?;
        doc["root"]["nodeId"]
            .as_i64()
            .context("DOM.getDocument returned no root")
    }

    /// non-ignored accessibility nodes, optionally filtered by name and role
    pub(super) async fn ax_query(
        &self,
        name: Option<&str>,
        role: Option<&str>,
    ) -> Result<Vec<Value>> {
        let mut params = json!({ "nodeId": self.root_node().await? });
        if let Some(n) = name {
            params["accessibleName"] = json!(n);
        }
        if let Some(r) = role {
            params["role"] = json!(r);
        }
        let res = self.call("Accessibility.queryAXTree", params).await?;
        shape::ax_nodes(&res)
    }

    /// visible text of the dom node behind an accessibility node, read in its frame
    async fn node_text(&self, f: &Frame, ax: &Value) -> Result<String> {
        let id = ax["backendDOMNodeId"]
            .as_i64()
            .context("ax node has no dom node")?;
        let node = Node {
            frame: f.clone(),
            id,
        };
        shape::text_or_null(&self.on(&node, INNER_TEXT, vec![]).await?)?
            .context("element text came back empty-handed")
    }

    /// accessibility nodes with this role and name. elements whose role takes no
    /// name (listitem, paragraph) fall back to their visible text. shared by element
    /// facts and replay targets so both find things the same way.
    /// elements with this role, and this accessible name when one is given,
    /// in every frame of the tab
    pub(super) async fn matching(
        &mut self,
        role: &str,
        name: Option<&str>,
    ) -> Result<Vec<(Node, Value)>> {
        let mut hits = Vec::new();
        for f in self.frames().await? {
            for ax in self.ax_in(&f, Some(role)).await? {
                let matched = match name {
                    None => true,
                    Some(name) => {
                        let ax_name = ax_str(&ax, "name");
                        if ax_name.is_empty() {
                            same_name(&self.node_text(&f, &ax).await?, name)
                        } else {
                            same_name(&ax_name, name)
                        }
                    }
                };
                if matched {
                    let id = ax["backendDOMNodeId"]
                        .as_i64()
                        .context("ax node has no dom node")?;
                    hits.push((
                        Node {
                            frame: f.clone(),
                            id,
                        },
                        ax,
                    ));
                }
            }
        }
        Ok(hits)
    }

    /// wait until the dom has been quiet for a moment; false if it never went quiet
    pub async fn settle(&mut self) -> Result<bool> {
        // every frame waits at the same time; the page is settled only when all
        // of them are, since a frame still rendering would be read too early
        let frames = self.frames().await?;
        let client = &self.client;
        let waits = frames.iter().map(|f| async move {
            let call = client.call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": SETTLE, "executionContextId": f.world,
                        "arguments": [{ "value": QUIET_MS }, { "value": SETTLE_MAX_MS }],
                        "awaitPromise": true, "returnByValue": true }),
                Some(&f.session),
            );
            if f.main {
                // a script error is not the same as "never went quiet"; report it
                return shape::boolean(&shape::call_value(&call.await?)?);
            }
            // a child frame can be torn down mid-wait (ad slots) and then never
            // answers: past the cap, or on any error, it simply has not settled
            let cap = std::time::Duration::from_millis(SETTLE_MAX_MS + 1000);
            Ok(match tokio::time::timeout(cap, call).await {
                Ok(Ok(res)) => shape::call_value(&res)
                    .and_then(|v| shape::boolean(&v))
                    .unwrap_or(false),
                _ => false,
            })
        });
        let mut all = true;
        for settled in futures_util::future::join_all(waits).await {
            all &= settled?;
        }
        Ok(all)
    }

    /// sha256 of the current dom, so a receipt can name the exact page it saw
    pub async fn dom_sha256(&mut self) -> Result<String> {
        let html = self
            .call(
                "DOM.getOuterHTML",
                json!({ "nodeId": self.root_node().await? }),
            )
            .await?;
        let digest = Sha256::digest(html["outerHTML"].as_str().unwrap_or("").as_bytes());
        Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// names compared the way a person reads them: label markup often leaves
/// stray spaces (chrome reports "<label> <input> Remember me</label>" as
/// " Remember me"), which must not turn a real match into "no"
fn same_name(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

pub(super) fn ax_str(node: &Value, key: &str) -> String {
    node[key]["value"].as_str().unwrap_or("").to_string()
}

impl Page for CdpPage {
    async fn url(&mut self) -> Result<String> {
        let h = self.call("Page.getNavigationHistory", json!({})).await?;
        let i = h["currentIndex"]
            .as_u64()
            .context("no navigation history")? as usize;
        h["entries"][i]["url"]
            .as_str()
            .map(String::from)
            .context("history entry has no url")
    }

    async fn find_text(&mut self, text: &str) -> Result<Option<String>> {
        for f in self.frames().await? {
            let hit = self.in_frame(&f, FIND_TEXT, vec![json!(text)]).await?;
            if let Some(found) = shape::text_or_null(&hit)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    async fn field_value(&mut self, name: &str) -> Result<Lookup> {
        let mut fields = Vec::new();
        for f in self.frames().await? {
            // the main frame asks chrome to match the name; frames are filtered here
            let nodes = match f.main {
                true => self.ax_query(Some(name), None).await?,
                false => self
                    .ax_in(&f, None)
                    .await?
                    .into_iter()
                    .filter(|n| same_name(&ax_str(n, "name"), name))
                    .collect(),
            };
            fields.extend(
                nodes
                    .into_iter()
                    .filter(|n| FIELD_ROLES.contains(&ax_str(n, "role").as_str())),
            );
        }
        Ok(match fields.as_slice() {
            [] => Lookup::None,
            [one] => Lookup::One(shape::field_value(one)?),
            many => Lookup::Many(many.len()),
        })
    }

    async fn elements(&mut self, role: &str, name: Option<&str>) -> Result<Vec<Found>> {
        let mut out = Vec::new();
        for (node, ax) in self.matching(role, name).await? {
            // roles that take no name (listitem) are known by their visible text.
            // evidence only: whether it matched was already decided above
            let mut shown = ax_str(&ax, "name").trim().to_string();
            if shown.is_empty() {
                shown = self.node_text(&node.frame, &ax).await.unwrap_or_default();
            }
            out.push(Found {
                name: shown,
                states: shape::ax_states(&ax)?,
            });
        }
        Ok(out)
    }
}
