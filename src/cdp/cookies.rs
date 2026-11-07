//! moving a tab's cookies into witness's own chrome for a fresh look.
//! values are secrets: both calls are quiet, so -v never prints them, and
//! nothing here is written anywhere.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::{Browser, CdpPage};

/// fields chrome accepts back when setting a cookie
const KEEP: [&str; 7] = [
    "name", "value", "domain", "path", "secure", "httpOnly", "sameSite",
];

impl CdpPage {
    /// the cookies the browser would send to `url` (read-only)
    pub async fn cookies_for(&self, url: &str) -> Result<Vec<Value>> {
        let res = self
            .client
            .call_quiet(
                "Network.getCookies",
                json!({ "urls": [url] }),
                Some(&self.session),
            )
            .await?;
        Ok(res["cookies"]
            .as_array()
            .context("cookie answer has no list")?
            .clone())
    }
}

impl Browser {
    /// give this (witness-owned) browser the cookies read from another one
    pub async fn set_cookies(&self, cookies: &[Value]) -> Result<()> {
        let params: Vec<Value> = cookies
            .iter()
            .map(|c| {
                let mut p = serde_json::Map::new();
                for k in KEEP {
                    if let Some(v) = c.get(k) {
                        p.insert(k.into(), v.clone());
                    }
                }
                // session cookies (no expiry) stay session cookies
                if c["session"] == false
                    && let Some(e) = c.get("expires")
                {
                    p.insert("expires".into(), e.clone());
                }
                Value::Object(p)
            })
            .collect();
        self.client
            .call_quiet("Storage.setCookies", json!({ "cookies": params }), None)
            .await?;
        Ok(())
    }
}
