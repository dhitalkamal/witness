//! what a tab shows to assistive tech, flattened, for suggesting facts.
//! frames are read too; a frame's items count as content only when the iframe
//! holding it sits in content (a payment form in main, not an ad in an aside).

use std::collections::HashMap;

use anyhow::Result;
use serde_json::{Value, json};

use super::CdpPage;
use super::page::ax_str;
use super::shape;
use crate::check::Page;
use crate::domain::suggest::{AxItem, FIELD_ROLES, Snapshot};

/// one frame's accessibility tree, flattened
struct Tree {
    items: Vec<AxItem>,
    has_main: bool,
    /// whether each dom node (iframes included) sits inside main
    in_main: HashMap<i64, bool>,
}

fn read_tree(tree: &Value) -> Result<Tree> {
    // ancestry over every node; suggestions only from the ones assistive tech uses
    let all = shape::ax_all(tree)?;
    let nodes = shape::ax_nodes(tree)?;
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
    let node_id = |n: &Value| n["nodeId"].as_str().unwrap_or("").to_string();
    let in_main = |n: &Value| has_ancestor(&node_id(n), &|r| r == "main");
    let in_control =
        |n: &Value| has_ancestor(&node_id(n), &|r| r == "button" || FIELD_ROLES.contains(&r));
    let mut out = Tree {
        items: vec![],
        has_main: all.iter().any(|n| ax_str(n, "role") == "main"),
        in_main: all
            .iter()
            .filter_map(|n| Some((n["backendDOMNodeId"].as_i64()?, in_main(n))))
            .collect(),
    };
    // inline text boxes repeat their StaticText parent word for word
    for n in nodes
        .iter()
        .filter(|n| ax_str(n, "role") != "InlineTextBox" && !ax_str(n, "name").trim().is_empty())
    {
        out.items.push(AxItem {
            role: ax_str(n, "role"),
            name: ax_str(n, "name").trim().to_string(),
            // unreadable (e.g. masked password) becomes empty, and empty
            // fields are never suggested; this feeds suggestions, not verdicts
            value: shape::field_value(n).unwrap_or_default(),
            in_main: in_main(n),
            in_control: in_control(n),
        });
    }
    Ok(out)
}

impl CdpPage {
    pub async fn snapshot(&mut self) -> Result<Snapshot> {
        let mut items = Vec::new();
        // is this dom node, in this session, part of the page's content
        let mut content: HashMap<(String, i64), bool> = HashMap::new();
        let mut page_has_main = false;
        for f in self.frames().await? {
            let params = match f.main {
                true => json!({}),
                false => json!({ "frameId": f.frame_id }),
            };
            let raw = self
                .client
                .call("Accessibility.getFullAXTree", params, Some(&f.session))
                .await?;
            let tree = read_tree(&raw)?;
            // the main frame decides for itself; a child frame is content only
            // where its iframe is, and then by its own main area if it has one
            let holder = f
                .owner
                .as_ref()
                .map(|owner| content.get(owner).copied().unwrap_or(false));
            if f.main {
                page_has_main = tree.has_main;
            }
            let effective = |own: bool| match holder {
                None => own || !tree.has_main,
                Some(h) => h && (own || !tree.has_main),
            };
            for (node, own) in &tree.in_main {
                content.insert((f.session.clone(), *node), effective(*own));
            }
            for mut item in tree.items {
                // on a page with no main area suggest treats every item as content;
                // marking frame items as in main there would switch that off and
                // hide the whole top page, so they stay unmarked
                item.in_main = match holder {
                    None => item.in_main,
                    Some(_) => effective(item.in_main) && page_has_main,
                };
                items.push(item);
            }
        }
        Ok(Snapshot {
            url: self.url().await?,
            items,
        })
    }
}
