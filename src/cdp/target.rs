//! finding the one element a replay step names, and explaining when there isn't one.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::CdpPage;
use super::shape;
use crate::check::Page;
use crate::domain::route::Target;

/// a step that could not act on exactly one, reachable element
#[derive(Debug)]
pub enum Miss {
    /// nothing matched; the text says what the page has instead
    None(String),
    Many(usize, String),
    /// the target is there but another element sits on top of it
    Covered(String),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::None(what) => write!(f, "{what}"),
            Miss::Many(n, what) => write!(
                f,
                "{n} matches for {what}, refusing to pick one; add near = \"...\" or make it more specific"
            ),
            Miss::Covered(what) => write!(
                f,
                "something covers the target ({what}); witness did not click"
            ),
        }
    }
}

impl std::error::Error for Miss {}

// how close the element is to the text `near`, as [depth, gap]: depth is the
// levels up to the closest ancestor whose text contains it; gap breaks ties
// among elements sharing that ancestor (bare text beside checkboxes in one
// form) by the number of nodes between the element and the nearest text node
// holding `near`, in document order. [-1, -1] when no ancestor has the text
const NEAR_SCORE: &str = r#"function (near) {
  let d = 0, root = this;
  for (; root; root = root.parentElement, d++) {
    if ((root.innerText || "").includes(near)) break;
  }
  if (!root) return [-1, -1];
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  let i = 0, me = -1, gap = 1e9;
  const hits = [];
  for (let n = walk.currentNode; n; n = walk.nextNode(), i++) {
    if (n === this) me = i;
    if (n.nodeType === 3 && n.data.includes(near)) hits.push(i);
  }
  for (const h of hits) gap = Math.min(gap, Math.abs(h - me));
  return [d, gap];
}"#;

/// most names listed when explaining a missing target
const SHOWN: usize = 8;

impl CdpPage {
    /// the single element a target names, or Miss
    pub async fn resolve(&mut self, t: &Target) -> Result<i64> {
        let what = t.label();
        let mut ids = Vec::new();
        for node in self.matching(&t.role, t.name.as_deref()).await? {
            ids.push(
                node["backendDOMNodeId"]
                    .as_i64()
                    .context("target has no dom node")?,
            );
        }
        if ids.is_empty() {
            return Err(Miss::None(self.explain_missing(t).await).into());
        }
        let Some(near) = &t.near else {
            return pick(ids, what);
        };
        let mut scores = Vec::new();
        for id in &ids {
            let d = self.on_node(*id, NEAR_SCORE, vec![json!(near)]).await?;
            let pair = d
                .as_array()
                .and_then(|a| Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?)))
                .context("near check returned no score")?;
            scores.push(pair);
        }
        let best = scores.iter().copied().filter(|(d, _)| *d >= 0).min();
        let what = format!("{what} near {near:?}");
        match best {
            Some(b) => pick(
                ids.iter()
                    .zip(&scores)
                    .filter(|(_, s)| **s == b)
                    .map(|(i, _)| *i)
                    .collect(),
                what,
            ),
            None => Err(Miss::None(format!(
                "no {what}: {} found, none near that text",
                ids.len()
            ))
            .into()),
        }
    }

    /// "no button "Checkout" on .../shop.html; buttons here: "Add to cart", "Place order""
    async fn explain_missing(&mut self, t: &Target) -> String {
        let url = self
            .url()
            .await
            .unwrap_or_else(|_| "an unreadable url".into());
        let mut names: Vec<String> = Vec::new();
        let mut unnamed = 0;
        if let Ok(nodes) = self.ax_query(None, Some(&t.role)).await {
            for n in nodes {
                match n["name"]["value"].as_str().map(str::trim) {
                    Some(name) if !name.is_empty() => {
                        if !names.iter().any(|x| x == name) {
                            names.push(name.to_string());
                        }
                    }
                    _ => unnamed += 1,
                }
            }
        }
        let mut have = names
            .iter()
            .take(SHOWN)
            .map(|n| format!("{n:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        if names.len() > SHOWN {
            have.push_str(&format!(", and {} more", names.len() - SHOWN));
        }
        if unnamed > 0 {
            have.push_str(&format!(
                "{}{unnamed} without a name",
                if have.is_empty() { "" } else { ", " }
            ));
        }
        if have.is_empty() {
            have = "none".into();
        }
        format!("no {} on {url}; {}s here: {have}", t.label(), t.role)
    }

    /// call a function on the element in our isolated world
    pub(super) async fn on_node(
        &self,
        backend: i64,
        function: &str,
        args: Vec<Value>,
    ) -> Result<Value> {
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
}

fn pick(ids: Vec<i64>, what: String) -> Result<i64> {
    match ids.as_slice() {
        [one] => Ok(*one),
        [] => Err(Miss::None(format!("no {what} on the page")).into()),
        many => Err(Miss::Many(many.len(), what).into()),
    }
}
