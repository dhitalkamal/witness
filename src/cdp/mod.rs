//! chrome over the devtools protocol: our own client, no playwright.
//!
//! launcher finds and starts a throwaway chrome, client speaks cdp over a
//! websocket, page implements the check::Page port.

pub mod client;
pub mod launcher;
pub mod page;

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::process::{Child, Command};

pub use page::CdpPage;

use client::Client;

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// explicit chrome binary; otherwise WITNESS_CHROME, then known locations
    pub chrome: Option<PathBuf>,
    /// log every cdp message to stderr
    pub verbose: bool,
}

pub struct Browser {
    client: Arc<Client>,
    child: Child,
    // removed on drop; holds the throwaway profile so no real cookies are ever used
    _profile: tempfile::TempDir,
}

const START_TIMEOUT: Duration = Duration::from_secs(20);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

impl Browser {
    pub async fn launch(opts: LaunchOptions) -> Result<Browser> {
        let env = std::env::var_os("WITNESS_CHROME").map(PathBuf::from);
        let bin =
            launcher::find_chrome(opts.chrome.as_deref(), env, &launcher::default_candidates())?;
        let profile = tempfile::tempdir().context("creating temp profile")?;
        let mut child = Command::new(&bin)
            .args([
                "--headless=new",
                // port 0: chrome picks a free port and writes it to DevToolsActivePort
                "--remote-debugging-port=0",
                "--remote-debugging-address=127.0.0.1",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--disable-sync",
                "--disable-background-networking",
                "--mute-audio",
            ])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {}", bin.display()))?;

        let port_file = profile.path().join("DevToolsActivePort");
        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        let ws = loop {
            // the file can be half written on the first reads; keep polling until it parses
            if let Ok(text) = std::fs::read_to_string(&port_file)
                && let Ok(url) = launcher::ws_url_from_active_port(&text)
            {
                break url;
            }
            if let Some(status) = child.try_wait()? {
                bail!("chrome exited during startup ({status})");
            }
            if tokio::time::Instant::now() > deadline {
                bail!(
                    "chrome did not open its debugging port within {}s",
                    START_TIMEOUT.as_secs()
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let client = Arc::new(Client::connect(&ws, opts.verbose).await?);
        Ok(Browser {
            client,
            child,
            _profile: profile,
        })
    }

    /// open url in a new tab, wait for the load event plus `settle_ms`
    pub async fn open(&self, url: &str, settle_ms: u64) -> Result<CdpPage> {
        let c = &self.client;
        let target = c
            .call("Target.createTarget", json!({ "url": "about:blank" }), None)
            .await?;
        let target_id = target["targetId"].as_str().context("no targetId")?;
        let attached = c
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .context("no sessionId")?
            .to_string();
        let s = Some(session.as_str());
        c.call("Page.enable", json!({}), s).await?;

        let mut events = c.events();
        let nav = c.call("Page.navigate", json!({ "url": url }), s).await?;
        if let Some(err) = nav["errorText"].as_str().filter(|e| !e.is_empty()) {
            bail!("could not open {url}: {err}");
        }
        let frame_id = nav["frameId"].as_str().context("no frameId")?.to_string();
        tokio::time::timeout(LOAD_TIMEOUT, async {
            while let Ok(ev) = events.recv().await {
                if ev.method == "Page.loadEventFired" && ev.session.as_deref() == s {
                    return;
                }
            }
        })
        .await
        .with_context(|| {
            format!(
                "{url} did not finish loading within {}s",
                LOAD_TIMEOUT.as_secs()
            )
        })?;
        tokio::time::sleep(Duration::from_millis(settle_ms)).await;

        let world = c
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame_id, "worldName": "witness" }),
                s,
            )
            .await?;
        let world = world["executionContextId"]
            .as_i64()
            .context("no isolated world")?;
        Ok(CdpPage {
            client: c.clone(),
            session,
            world,
        })
    }

    /// close chrome; the temp profile is removed when self drops
    pub async fn close(mut self) {
        let _ = self.client.call("Browser.close", json!({}), None).await;
        if tokio::time::timeout(Duration::from_secs(5), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}
