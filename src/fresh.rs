//! a fresh look: reading the agent's own tab inherits whatever that tab
//! believes, optimistic updates the server never stored included. this opens
//! the tab's url in witness's own throwaway chrome, with the cookies the
//! agent's browser would send to it, so the page is rebuilt from the server.
//! logins kept outside cookies (localStorage tokens) do not carry over.

use std::path::PathBuf;

use anyhow::Result;

use crate::cdp::popup::Blocked;
use crate::cdp::{Browser, CdpPage, LaunchOptions};
use crate::check::Page;

pub struct FreshFrom<'a> {
    /// the agent's chrome (loopback only, read-only)
    pub cdp: &'a str,
    pub tab: Option<&'a str>,
    pub chrome: Option<PathBuf>,
    pub verbose: bool,
    pub settle_ms: u64,
}

/// witness's browser (close it when done), the freshly opened page or why it
/// cannot be compared, and the agent tab's url
pub async fn open_fresh(from: FreshFrom<'_>) -> Result<(Browser, Result<CdpPage>, String)> {
    let agent = Browser::attach(from.cdp, from.verbose).await?;
    let read = async {
        let mut tab = agent.inspect(from.tab).await?;
        let url = tab.url().await?;
        let cookies = tab.cookies_for(&url).await?;
        anyhow::Ok((url, cookies))
    }
    .await;
    // only a disconnect: the agent's browser and tab stay as they were
    agent.close().await;
    let (url, cookies) = read?;

    let own = Browser::launch(LaunchOptions {
        chrome: from.chrome,
        verbose: from.verbose,
        show: false,
    })
    .await?;
    if let Err(e) = own.set_cookies(&cookies).await {
        own.close().await;
        return Err(e);
    }
    let opened = match own.open(&url, from.settle_ms).await {
        Ok(mut page) => landed(&mut page, &url).await.map(|()| page),
        Err(e) => Err(e),
    };
    Ok((own, opened, url))
}

/// a fresh load that ends somewhere else (a login page, an expired session)
/// says nothing about the agent's page: compare nothing rather than say no
async fn landed(page: &mut CdpPage, want: &str) -> Result<()> {
    let got = page.url().await?;
    let strip = |u: &str| u.split('#').next().unwrap_or("").to_string();
    if strip(&got) != strip(want) {
        return Err(Blocked(format!(
            "the fresh load ended on {got}, not on the tab's {want} (a login page or an expired session?); nothing was compared"
        ))
        .into());
    }
    Ok(())
}
