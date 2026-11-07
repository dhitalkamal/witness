//! witness cli.
//!
//! exit codes: 0 every fact yes, 1 any fact no, 2 unknowns but no no,
//! 3 witness itself could not run (bad args, bad facts file, chrome or page
//! failed to open). 3 is kept apart from 2 so a broken setup never reads as
//! "could not tell".

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use witness::cdp::{Browser, LaunchOptions};
use witness::check::{self, Page};
use witness::domain::{Verdict, exit_code, parse_facts};
use witness::receipt::{Receipt, now_ms};

const TOOL_ERROR: u8 = 3;

#[derive(Parser)]
#[command(
    name = "witness",
    version,
    about = "proves what really happened on a web page"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// check a facts file against a page
    Check {
        /// toml file with [[fact]] entries
        facts: PathBuf,
        /// page to open in a fresh throwaway chrome
        #[arg(long, conflicts_with = "cdp", required_unless_present = "cdp")]
        url: Option<String>,
        /// read-only check of a tab in a chrome that is already running
        /// (http://127.0.0.1:PORT or its ws:// browser url; loopback only)
        #[arg(long)]
        cdp: Option<String>,
        /// with --cdp: part of the url of the tab to check
        #[arg(long, requires = "cdp")]
        tab: Option<String>,
        /// chrome binary (default: WITNESS_CHROME, then known locations)
        #[arg(long)]
        chrome: Option<PathBuf>,
        /// extra wait after the load event, for late scripts
        #[arg(long, default_value_t = 500)]
        settle_ms: u64,
        /// where receipts go
        #[arg(long, default_value = ".witness/receipts")]
        receipts: PathBuf,
        /// log devtools protocol traffic to stderr
        #[arg(short, long)]
        verbose: bool,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            // --help and --version are not errors
            return if e.use_stderr() {
                ExitCode::from(TOOL_ERROR)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    match rt.block_on(run(cli)) {
        Ok(v) => ExitCode::from(exit_code(v) as u8),
        Err(e) => {
            eprintln!("witness: {e:#}");
            ExitCode::from(TOOL_ERROR)
        }
    }
}

async fn run(cli: Cli) -> Result<Verdict> {
    let Cmd::Check {
        facts,
        url,
        cdp,
        tab,
        chrome,
        settle_ms,
        receipts,
        verbose,
    } = cli.cmd;
    let src =
        std::fs::read_to_string(&facts).with_context(|| format!("reading {}", facts.display()))?;
    // parse before launching chrome so a typo fails fast
    let facts = parse_facts(&src)?;
    let started = now_ms();

    // clap guarantees exactly one of --url and --cdp
    let (browser, opened, mode) = match (&url, &cdp) {
        (Some(url), _) => {
            let b = Browser::launch(LaunchOptions { chrome, verbose }).await?;
            let p = b.open(url, settle_ms).await;
            (b, p, "launch")
        }
        (None, Some(addr)) => {
            let b = Browser::attach(addr, verbose).await?;
            let p = b.inspect(tab.as_deref()).await;
            (b, p, "attach")
        }
        (None, None) => unreachable!("clap requires --url or --cdp"),
    };
    let mut page = match opened {
        Ok(p) => p,
        Err(e) => {
            browser.close().await;
            return Err(e);
        }
    };
    let (results, verdict) = check::run(&mut page, &facts).await;
    let url_final = page.url().await.ok();
    let dom_sha256 = page.dom_sha256().await.ok();
    browser.close().await;

    for r in &results {
        let what = serde_json::to_string(&r.fact.check).unwrap_or_default();
        let not = if r.fact.negate { "not " } else { "" };
        let why = r
            .detail
            .as_deref()
            .map(|d| format!("  ({d})"))
            .unwrap_or_default();
        eprintln!(
            "{:<7} {not}{what}{why}",
            format!("{:?}", r.verdict).to_lowercase()
        );
    }
    let receipt = Receipt {
        witness_version: env!("CARGO_PKG_VERSION"),
        mode,
        url_requested: url,
        url_final,
        dom_sha256,
        started_unix_ms: started,
        finished_unix_ms: now_ms(),
        verdict,
        facts: results,
    };
    let path = receipt.write_to(&receipts)?;
    eprintln!(
        "{} -> {}",
        format!("{verdict:?}").to_lowercase(),
        path.display()
    );
    Ok(verdict)
}
