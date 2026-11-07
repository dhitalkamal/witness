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
use witness::domain::suggest::{Snapshot, suggest, to_toml};
use witness::domain::{Verdict, exit_code, parse_facts};
use witness::mcp::{self, tools::CheckTool};
use witness::receipt::now_ms;
use witness::run::{self, INDEPENDENT, Run};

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
    /// save what a tab shows to assistive tech, to compare against later with suggest --since
    Snapshot {
        /// chrome to read from (http://127.0.0.1:PORT; loopback only)
        #[arg(long)]
        cdp: String,
        /// part of the url of the tab to read
        #[arg(long)]
        tab: Option<String>,
        /// where to write the snapshot; required and never overwritten (it holds page text)
        #[arg(short, long)]
        out: PathBuf,
    },
    /// print proposed facts for a tab as a facts file
    Suggest {
        /// chrome to read from (http://127.0.0.1:PORT; loopback only)
        #[arg(long)]
        cdp: String,
        /// part of the url of the tab to read
        #[arg(long)]
        tab: Option<String>,
        /// snapshot taken before the step; what changed since is suggested first
        #[arg(long)]
        since: Option<PathBuf>,
    },
    /// run as an mcp server on stdio, offering the check tool to ai agents
    Mcp {
        /// where receipts go; tool calls cannot change this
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
    let (facts, url, cdp, tab, chrome, settle_ms, receipts, verbose) = match cli.cmd {
        Cmd::Snapshot { cdp, tab, out } => {
            let snap = read_snapshot(&cdp, tab.as_deref()).await?;
            // create_new: refuse to replace an existing file, snapshots hold page text
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&out)
                .with_context(|| {
                    format!("{} already exists or cannot be created", out.display())
                })?;
            std::io::Write::write_all(&mut file, serde_json::to_string_pretty(&snap)?.as_bytes())?;
            eprintln!("snapshot of {} -> {}", snap.url, out.display());
            return Ok(Verdict::Yes);
        }
        Cmd::Suggest { cdp, tab, since } => {
            let before: Option<Snapshot> = match since {
                Some(p) => {
                    let text = std::fs::read_to_string(&p)
                        .with_context(|| format!("reading {}", p.display()))?;
                    Some(serde_json::from_str(&text).context("--since is not a witness snapshot")?)
                }
                None => None,
            };
            let after = read_snapshot(&cdp, tab.as_deref()).await?;
            print!("{}", to_toml(&suggest(before.as_ref(), &after)));
            return Ok(Verdict::Yes);
        }
        Cmd::Mcp { receipts, verbose } => {
            mcp::serve(CheckTool { receipts, verbose }).await?;
            // stdin closed: a clean shutdown, exit 0
            return Ok(Verdict::Yes);
        }
        Cmd::Check {
            facts,
            url,
            cdp,
            tab,
            chrome,
            settle_ms,
            receipts,
            verbose,
        } => (facts, url, cdp, tab, chrome, settle_ms, receipts, verbose),
    };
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
    let run = Run {
        mode,
        url_requested: url,
        facts: &facts,
        // a facts file given on the command line comes from the person running witness
        facts_source: INDEPENDENT,
        receipts: &receipts,
        started_unix_ms: started,
    };
    let checked = run::finish(browser, opened, run).await?;

    for r in &checked.results {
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
    eprintln!(
        "{} -> {}",
        format!("{:?}", checked.verdict).to_lowercase(),
        checked.receipt.display()
    );
    Ok(checked.verdict)
}

/// attach read-only, wait for the page to settle, read its accessibility tree
async fn read_snapshot(cdp: &str, tab: Option<&str>) -> Result<Snapshot> {
    let browser = Browser::attach(cdp, false).await?;
    let snap = async {
        let mut page = browser.inspect(tab).await?;
        page.settle().await?;
        page.snapshot().await
    }
    .await;
    browser.close().await;
    snap
}
