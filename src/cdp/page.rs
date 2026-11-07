//! the real check::Page: one tab, read through cdp.
//!
//! text lookups run in an isolated javascript world, so page scripts cannot
//! patch the functions we call. roles, names and field values come from
//! chrome's accessibility tree in the browser process, out of the page's reach.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::client::Client;
use super::shape;
use crate::check::element::Found;
use crate::check::{Lookup, Page};
use crate::domain::suggest::{AxItem, FIELD_ROLES, Snapshot};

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
}

impl CdpPage {
    /// a handle that resolves when a popup opens in this tab
    pub fn popups(&self) -> super::popup::PopupSentinel {
        self.popup.clone()
    }

    pub(super) async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.client.call(method, params, Some(&self.session)).await
    }

    /// run a function in our isolated world; arguments travel as data, never as source
    async fn in_world(&self, function: &str, args: Vec<Value>) -> Result<Value> {
        let args: Vec<Value> = args.into_iter().map(|v| json!({ "value": v })).collect();
        let res = self
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": function, "executionContextId": self.world,
                        "arguments": args, "returnByValue": true }),
            )
            .await?;
        shape::call_value(&res)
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

    /// visible text of the dom node behind an accessibility node, read in our world
    async fn node_text(&self, ax: &Value) -> Result<String> {
        let backend = ax["backendDOMNodeId"]
            .as_i64()
            .context("ax node has no dom node")?;
        let obj = self
            .call(
                "DOM.resolveNode",
                json!({ "backendNodeId": backend, "executionContextId": self.world }),
            )
            .await?;
        let object_id = obj["object"]["objectId"]
            .as_str()
            .context("could not resolve dom node")?;
        let res = self
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": INNER_TEXT, "objectId": object_id, "returnByValue": true }),
            )
            .await?;
        shape::text_or_null(&shape::call_value(&res)?)?
            .context("element text came back empty-handed")
    }

    /// accessibility nodes with this role and name. elements whose role takes no
    /// name (listitem, paragraph) fall back to their visible text. shared by element
    /// facts and replay targets so both find things the same way.
    /// elements with this role, and this accessible name when one is given
    pub(super) async fn matching(&self, role: &str, name: Option<&str>) -> Result<Vec<Value>> {
        let mut hits = Vec::new();
        for node in self.ax_query(None, Some(role)).await? {
            let Some(name) = name else {
                hits.push(node);
                continue;
            };
            let ax_name = ax_str(&node, "name");
            let matched = if ax_name.is_empty() {
                same_name(&self.node_text(&node).await?, name)
            } else {
                same_name(&ax_name, name)
            };
            if matched {
                hits.push(node);
            }
        }
        Ok(hits)
    }

    /// wait until the dom has been quiet for a moment; false if it never went quiet
    pub async fn settle(&mut self) -> Result<bool> {
        let res = self
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": SETTLE, "executionContextId": self.world,
                        "arguments": [{ "value": QUIET_MS }, { "value": SETTLE_MAX_MS }],
                        "awaitPromise": true, "returnByValue": true }),
            )
            .await?;
        // a script error is not the same as "never went quiet"; report it as an error
        shape::boolean(&shape::call_value(&res)?)
    }

    /// what the page shows to assistive tech, flattened, for suggesting facts
    pub async fn snapshot(&mut self) -> Result<Snapshot> {
        let tree = self.call("Accessibility.getFullAXTree", json!({})).await?;
        // ancestry over every node; suggestions only from the ones assistive tech uses
        let all = shape::ax_all(&tree)?;
        let nodes = shape::ax_nodes(&tree)?;
        // parent links, to tell what sits inside the main landmark
        let parent: HashMap<String, (String, String)> = all
            .iter()
            .filter_map(|n| {
                let id = n["nodeId"].as_str()?.to_string();
                let up = n["parentId"].as_str().unwrap_or("").to_string();
                Some((id, (up, ax_str(n, "role"))))
            })
            .collect();
        // is there an ancestor (not the node itself) whose role passes the test
        let has_ancestor = |start: &str, want: &dyn Fn(&str) -> bool| {
            let mut id = parent
                .get(start)
                .map(|(up, _)| up.clone())
                .unwrap_or_default();
            // bounded walk: a malformed tree must not loop forever
            for _ in 0..200 {
                let Some((up, role)) = parent.get(&id) else {
                    return false;
                };
                if want(role) {
                    return true;
                }
                id = up.clone();
            }
            false
        };
        let in_main = |id: &str| has_ancestor(id, &|r| r == "main");
        let in_control =
            |id: &str| has_ancestor(id, &|r| r == "button" || FIELD_ROLES.contains(&r));
        let items = nodes
            .iter()
            // inline text boxes repeat their StaticText parent word for word
            .filter(|n| {
                ax_str(n, "role") != "InlineTextBox" && !ax_str(n, "name").trim().is_empty()
            })
            .map(|n| AxItem {
                role: ax_str(n, "role"),
                name: ax_str(n, "name").trim().to_string(),
                // unreadable (e.g. masked password) becomes empty, and empty
                // fields are never suggested; this feeds suggestions, not verdicts
                value: shape::field_value(n).unwrap_or_default(),
                in_main: in_main(n["nodeId"].as_str().unwrap_or("")),
                in_control: in_control(n["nodeId"].as_str().unwrap_or("")),
            })
            .collect();
        Ok(Snapshot {
            url: self.url().await?,
            items,
        })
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

fn ax_str(node: &Value, key: &str) -> String {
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
        shape::text_or_null(&self.in_world(FIND_TEXT, vec![json!(text)]).await?)
    }

    async fn field_value(&mut self, name: &str) -> Result<Lookup> {
        let fields: Vec<_> = self
            .ax_query(Some(name), None)
            .await?
            .into_iter()
            .filter(|n| FIELD_ROLES.contains(&ax_str(n, "role").as_str()))
            .collect();
        Ok(match fields.as_slice() {
            [] => Lookup::None,
            [one] => Lookup::One(shape::field_value(one)?),
            many => Lookup::Many(many.len()),
        })
    }

    async fn elements(&mut self, role: &str, name: Option<&str>) -> Result<Vec<Found>> {
        let hits = self.matching(role, name).await?;
        hits.iter()
            .map(|n| {
                Ok(Found {
                    name: ax_str(n, "name").trim().to_string(),
                    states: shape::ax_states(n)?,
                })
            })
            .collect()
    }
}
