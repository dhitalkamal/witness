//! --show: make a replay followable by eye.

use std::time::Duration;

use serde_json::json;

use super::CdpPage;
use super::frames::Node;

impl CdpPage {
    /// pause, drawing chrome's inspector highlight over the target. the overlay is
    /// drawn by chrome, not inserted into the page, so checks see the same dom.
    /// cosmetic only: a failed highlight just means no highlight.
    pub(super) async fn spotlight(&self, node: Option<&Node>, ms: u64) {
        if let Some(n) = node {
            let config = json!({
                "contentColor": { "r": 255, "g": 196, "b": 0, "a": 0.35 },
                "borderColor": { "r": 255, "g": 120, "b": 0, "a": 1.0 },
            });
            // the overlay lives in the session that owns the element's frame
            let s = Some(n.frame.session.as_str());
            let _ = self.client.call("Overlay.enable", json!({}), s).await;
            let _ = self
                .client
                .call(
                    "Overlay.highlightNode",
                    json!({ "highlightConfig": config, "backendNodeId": n.id }),
                    s,
                )
                .await;
        }
        tokio::time::sleep(Duration::from_millis(ms)).await;
        if let Some(n) = node {
            let s = Some(n.frame.session.as_str());
            let _ = self
                .client
                .call("Overlay.hideHighlight", json!({}), s)
                .await;
        }
    }
}
