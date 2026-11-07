//! --show: make a replay followable by eye.

use std::time::Duration;

use serde_json::json;

use super::CdpPage;

impl CdpPage {
    /// pause, drawing chrome's inspector highlight over the target. the overlay is
    /// drawn by chrome, not inserted into the page, so checks see the same dom.
    /// cosmetic only: a failed highlight just means no highlight.
    pub(super) async fn spotlight(&self, node: Option<i64>, ms: u64) {
        if let Some(n) = node {
            let config = json!({
                "contentColor": { "r": 255, "g": 196, "b": 0, "a": 0.35 },
                "borderColor": { "r": 255, "g": 120, "b": 0, "a": 1.0 },
            });
            let _ = self.call("Overlay.enable", json!({})).await;
            let _ = self
                .call(
                    "Overlay.highlightNode",
                    json!({ "highlightConfig": config, "backendNodeId": n }),
                )
                .await;
        }
        tokio::time::sleep(Duration::from_millis(ms)).await;
        if node.is_some() {
            let _ = self.call("Overlay.hideHighlight", json!({})).await;
        }
    }
}
