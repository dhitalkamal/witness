//! chrome over the devtools protocol: our own client, no playwright.
//!
//! launcher finds and starts a throwaway chrome, client speaks cdp over a
//! websocket, page implements the check::Page port.

pub mod act;
pub mod attach;
pub mod client;
mod cookies;
pub mod dialogs;
mod frames;
pub mod launcher;
pub mod page;
pub mod popup;
pub mod shape;
mod show;
mod snapshot;
pub mod target;

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::process::{Child, Command};

pub use page::CdpPage;

use client::Client;
use popup::{Blocked, PopupSentinel};

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// explicit chrome binary; otherwise WITNESS_CHROME, then known locations
    pub chrome: Option<PathBuf>,
    /// log every cdp message to stderr
    pub verbose: bool,
    /// open a visible window (needs a full chrome, not the headless shell)
    pub show: bool,
}

pub struct Browser {
    client: Arc<Client>,
    endpoint: String,
    /// set when witness started this chrome; None when attached to someone else's
    owned: Option<Owned>,
}

struct Owned {
    child: Child,
    // removed on drop; holds the throwaway profile so no real cookies are ever used
    _profile: tempfile::TempDir,
}

const START_TIMEOUT: Duration = Duration::from_secs(20);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

impl Browser {
    pub async fn launch(opts: LaunchOptions) -> Result<Browser> {
        let env = std::env::var_os("WITNESS_CHROME").map(PathBuf::from);
        let bin = launcher::pick_chrome(
            opts.chrome.as_deref(),
            env,
            &launcher::default_candidates(),
            opts.show,
        )?;
        let profile = tempfile::tempdir().context("creating temp profile")?;
        let mut child = Command::new(&bin)
            .args([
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
            // the same desktop size visible or not: layout (and what covers what)
            // depends on it, so a route must see one page in both modes
            .arg("--window-size=1280,900")
            // isolate sites like desktop chrome does, so frames from another site
            // run in their own process here too and replay meets what users meet
            .arg("--site-per-process")
            .args((!opts.show).then_some("--headless=new"))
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
            endpoint: ws,
            owned: Some(Owned {
                child,
                _profile: profile,
            }),
        })
    }

    /// connect to a chrome someone else started. read-only: see inspect and open.
    pub async fn attach(addr: &str, verbose: bool) -> Result<Browser> {
        let ws = attach::resolve_ws(addr).await?;
        let client = Arc::new(Client::connect(&ws, verbose).await?);
        Ok(Browser {
            client,
            endpoint: ws,
            owned: None,
        })
    }

    /// browser websocket url, for handing to another witness or a test
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// open page tabs, in the browser's order
    pub async fn tabs(&self) -> Result<Vec<attach::Tab>> {
        let res = self
            .client
            .call("Target.getTargets", json!({}), None)
            .await?;
        let infos = res["targetInfos"].as_array().cloned().unwrap_or_default();
        Ok(infos
            .iter()
            .filter(|t| t["type"] == "page")
            .map(|t| attach::Tab {
                id: t["targetId"].as_str().unwrap_or("").to_string(),
                url: t["url"].as_str().unwrap_or("").to_string(),
            })
            .collect())
    }

    /// attach to an existing tab without touching it: no navigation, no input
    pub async fn inspect(&self, filter: Option<&str>) -> Result<CdpPage> {
        let tabs = self.tabs().await?;
        let tab = attach::choose_tab(&tabs, filter)?;
        let session = self.session_for(&tab.id).await?;
        // enabling page events changes nothing in the tab. a tab frozen by a popup
        // that opened before we attached never answers, and chrome does not
        // report that popup to a new client, so a slow answer is all we can see
        let popup = PopupSentinel::start(&self.client, &session);
        let s = Some(session.as_str());
        tokio::time::timeout(
            popup::ANSWER_WITHIN,
            self.client.call("Page.enable", json!({}), s),
        )
        .await
        .map_err(|_| Blocked::unanswered())??;
        let mut watch = popup.clone();
        let read = async {
            let tree = self.client.call("Page.getFrameTree", json!({}), s).await?;
            let frame_id = tree["frameTree"]["frame"]["id"]
                .as_str()
                .context("tab has no main frame")?
                .to_string();
            self.isolated_page(session.clone(), &frame_id, popup).await
        };
        tokio::select! {
            page = read => page,
            blocked = watch.opened() => Err(blocked.into()),
        }
    }

    async fn session_for(&self, target_id: &str) -> Result<String> {
        let attached = self
            .client
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        Ok(attached["sessionId"]
            .as_str()
            .context("no sessionId")?
            .to_string())
    }

    /// our own javascript world in the tab, out of reach of page scripts
    async fn isolated_page(
        &self,
        session: String,
        frame_id: &str,
        popup: PopupSentinel,
    ) -> Result<CdpPage> {
        let world = self
            .client
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame_id, "worldName": "witness" }),
                Some(&session),
            )
            .await?;
        let world = world["executionContextId"]
            .as_i64()
            .context("no isolated world")?;
        let children = frames::Children::start(&self.client, &session).await?;
        Ok(CdpPage {
            client: self.client.clone(),
            session,
            world,
            popup,
            children,
            worlds: Default::default(),
        })
    }

    /// open url in a new tab, wait for the load event plus `settle_ms`
    pub async fn open(&self, url: &str, settle_ms: u64) -> Result<CdpPage> {
        if self.owned.is_none() {
            bail!(
                "attach mode is read-only: witness will not open or navigate tabs in a browser it did not start"
            );
        }
        let c = &self.client;
        let target = c
            .call("Target.createTarget", json!({ "url": "about:blank" }), None)
            .await?;
        let target_id = target["targetId"].as_str().context("no targetId")?;
        let session = self.session_for(target_id).await?;
        let s = Some(session.as_str());
        c.call("Page.enable", json!({}), s).await?;
        // listen before navigating: a popup while loading blocks the load event
        let popup = PopupSentinel::start(c, &session);
        let mut watch = popup.clone();
        let load = async {
            let mut events = c.events();
            let nav = c.call("Page.navigate", json!({ "url": url }), s).await?;
            if let Some(err) = nav["errorText"].as_str().filter(|e| !e.is_empty()) {
                bail!("could not open {url}: {err}");
            }
            let frame_id = nav["frameId"].as_str().context("no frameId")?.to_string();
            tokio::time::timeout(
                LOAD_TIMEOUT,
                client::wait_for(&mut events, "Page.loadEventFired", s),
            )
            .await
            .with_context(|| {
                format!(
                    "{url} did not finish loading within {}s",
                    LOAD_TIMEOUT.as_secs()
                )
            })?
            .with_context(|| format!("could not confirm {url} finished loading"))?;
            tokio::time::sleep(Duration::from_millis(settle_ms)).await;
            self.isolated_page(session.clone(), &frame_id, popup).await
        };
        tokio::select! {
            page = load => page,
            blocked = watch.opened() => Err(blocked.into()),
        }
    }

    /// close chrome; the temp profile is removed when self drops
    /// owned: close chrome (the temp profile goes when self drops).
    /// attached: only disconnect; the user's browser and tabs stay as they were.
    pub async fn close(self) {
        let Some(mut owned) = self.owned else {
            // dropping the client closes our websocket, which ends every session
            // we attached; chrome itself keeps running
            return;
        };
        let _ = self.client.call("Browser.close", json!({}), None).await;
        if tokio::time::timeout(Duration::from_secs(5), owned.child.wait())
            .await
            .is_err()
        {
            let _ = owned.child.kill().await;
        }
    }
}
