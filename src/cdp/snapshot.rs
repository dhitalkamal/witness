//! what a tab shows to assistive tech, flattened, for suggesting facts

use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use super::CdpPage;
use super::page::ax_str;
use super::shape;
use crate::check::Page;
use crate::domain::suggest::{AxItem, FIELD_ROLES, Snapshot};

impl CdpPage {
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
}
