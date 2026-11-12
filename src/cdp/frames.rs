//! iframes. a tab is a tree of frames: frames from the page's own site share
//! its devtools session, frames from another site run in their own process and
//! get a session of their own (auto-attached when the page is set up). every
//! lookup runs in each frame; every node remembers the frame it came from.

use std::collections::HashMap;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::CdpPage;
use super::shape;

mod children;
pub(super) use children::Children;

/// one frame to read or act in
#[derive(Debug, Clone)]
pub(super) struct Frame {
    pub session: String,
    pub frame_id: String,
    /// our isolated javascript world in this frame
    pub world: i64,
    /// where this frame's session viewport sits on the page: element boxes are
    /// reported in session coordinates, so add this to get page coordinates.
    /// 0 for every frame in the page's own process
    pub viewport: (f64, f64),
    /// where this frame's own content box sits on the page: subtract it from a
    /// page point to get the point inside the frame (for elementFromPoint)
    pub origin: (f64, f64),
    pub main: bool,
    /// the iframe element holding this frame: (session it lives in, its node id).
    /// None for the main frame
    pub owner: Option<(String, i64)>,
}

/// an element in some frame
#[derive(Debug, Clone)]
pub(super) struct Node {
    pub frame: Frame,
    pub id: i64,
}

/// frame ids in a frame tree, depth first
fn frame_ids(tree: &Value, out: &mut Vec<String>) {
    if let Some(id) = tree["frame"]["id"].as_str() {
        out.push(id.to_string());
    }
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        frame_ids(child, out);
    }
}

impl CdpPage {
    /// every frame in the tab, the main frame first
    pub(super) async fn frames(&mut self) -> Result<Vec<Frame>> {
        let mut out = Vec::new();
        let mut todo = vec![(self.session.clone(), (0.0, 0.0), None)];
        while let Some((session, viewport, root_owner)) = todo.pop() {
            let tree = self
                .client
                .call("Page.getFrameTree", json!({}), Some(&session))
                .await?;
            let mut ids = Vec::new();
            frame_ids(&tree["frameTree"], &mut ids);
            for (i, id) in ids.into_iter().enumerate() {
                let main = session == self.session && i == 0;
                let world = self.world_in(&session, &id, main).await?;
                // the session's root frame fills its viewport; others sit in an owner element
                let (origin, owner) = match i {
                    0 => (viewport, root_owner.clone()),
                    _ => {
                        let (x, y, node) = self.owner_box(&session, &id).await?;
                        (
                            (viewport.0 + x, viewport.1 + y),
                            Some((session.clone(), node)),
                        )
                    }
                };
                out.push(Frame {
                    session: session.clone(),
                    frame_id: id,
                    world,
                    viewport,
                    origin,
                    main,
                    owner,
                });
            }
            for child in self.children.under(&session) {
                let tree = self
                    .client
                    .call("Page.getFrameTree", json!({}), Some(&child))
                    .await?;
                let root = tree["frameTree"]["frame"]["id"]
                    .as_str()
                    .context("frame has no id")?
                    .to_string();
                let (x, y, node) = self.owner_box(&session, &root).await?;
                todo.push((
                    child,
                    (viewport.0 + x, viewport.1 + y),
                    Some((session.clone(), node)),
                ));
            }
        }
        Ok(out)
    }

    /// our world in a frame, made once per page state (cleared after each action)
    async fn world_in(&mut self, session: &str, frame: &str, main: bool) -> Result<i64> {
        if main {
            return Ok(self.world);
        }
        let key = (session.to_string(), frame.to_string());
        if let Some(w) = self.worlds.get(&key) {
            return Ok(*w);
        }
        let w = self
            .client
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame, "worldName": "witness" }),
                Some(session),
            )
            .await?;
        let w = w["executionContextId"]
            .as_i64()
            .context("no isolated world in frame")?;
        self.worlds.insert(key, w);
        Ok(w)
    }

    /// top-left of a frame's content box, in the coordinates of the session
    /// that holds its owner element (the iframe tag), plus that element's node id
    async fn owner_box(&self, parent: &str, frame: &str) -> Result<(f64, f64, i64)> {
        let owner = self
            .client
            .call(
                "DOM.getFrameOwner",
                json!({ "frameId": frame }),
                Some(parent),
            )
            .await?;
        let node = owner["backendNodeId"]
            .as_i64()
            .context("frame has no owner element")?;
        let bx = self
            .client
            .call(
                "DOM.getBoxModel",
                json!({ "backendNodeId": node }),
                Some(parent),
            )
            .await?;
        let q = &bx["model"]["content"];
        Ok((
            q[0].as_f64().context("frame box has no x")?,
            q[1].as_f64().context("frame box has no y")?,
            node,
        ))
    }

    /// accessibility nodes in one frame with this role (all roles when None)
    pub(super) async fn ax_in(&self, f: &Frame, role: Option<&str>) -> Result<Vec<Value>> {
        if f.main {
            return self.ax_query(None, role).await;
        }
        let res = self
            .client
            .call(
                "Accessibility.getFullAXTree",
                json!({ "frameId": f.frame_id }),
                Some(&f.session),
            )
            .await?;
        let nodes = shape::ax_nodes(&res)?;
        Ok(nodes
            .into_iter()
            .filter(|n| role.is_none_or(|r| n["role"]["value"] == r))
            .collect())
    }

    /// run a function on an element in its frame's isolated world
    pub(super) async fn on(&self, node: &Node, function: &str, args: Vec<Value>) -> Result<Value> {
        let f = &node.frame;
        let obj = self
            .client
            .call(
                "DOM.resolveNode",
                json!({ "backendNodeId": node.id, "executionContextId": f.world }),
                Some(&f.session),
            )
            .await?;
        let object_id = obj["object"]["objectId"]
            .as_str()
            .context("could not resolve dom node")?;
        let args: Vec<Value> = args.into_iter().map(|v| json!({ "value": v })).collect();
        let res = self
            .client
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": function, "objectId": object_id,
                        "arguments": args, "returnByValue": true }),
                Some(&f.session),
            )
            .await?;
        shape::call_value(&res)
    }

    /// run a function in a frame's world, with no element
    pub(super) async fn in_frame(
        &self,
        f: &Frame,
        function: &str,
        args: Vec<Value>,
    ) -> Result<Value> {
        let args: Vec<Value> = args.into_iter().map(|v| json!({ "value": v })).collect();
        let res = self
            .client
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": function, "executionContextId": f.world,
                        "arguments": args, "returnByValue": true }),
                Some(&f.session),
            )
            .await?;
        shape::call_value(&res)
    }
}

/// worlds by (session, frame id)
pub(super) type Worlds = HashMap<(String, String), i64>;
