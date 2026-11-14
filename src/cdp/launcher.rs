//! finding and starting a throwaway chrome.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// first existing binary: explicit flag, then WITNESS_CHROME, then known locations.
/// an explicit path or env value that does not exist is an error, never a silent fallback.
pub fn find_chrome(
    explicit: Option<&Path>,
    env: Option<PathBuf>,
    candidates: &[PathBuf],
) -> Result<PathBuf> {
    for (source, path) in [
        ("--chrome", explicit.map(Path::to_path_buf)),
        ("WITNESS_CHROME", env),
    ] {
        if let Some(p) = path {
            if p.is_file() {
                return Ok(p);
            }
            bail!("{source} points at {}, which does not exist", p.display());
        }
    }
    candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .context("no chrome found; install chrome or set WITNESS_CHROME to a chrome binary")
}

/// like find_chrome, but for a visible window when `show`: chrome-headless-shell
/// cannot open one, so it is skipped among candidates and refused when named
pub fn pick_chrome(
    explicit: Option<&Path>,
    env: Option<PathBuf>,
    candidates: &[PathBuf],
    show: bool,
) -> Result<PathBuf> {
    if !show {
        return find_chrome(explicit, env, candidates);
    }
    let windowed: Vec<PathBuf> = candidates.iter().filter(|p| can_show(p)).cloned().collect();
    let chosen = find_chrome(explicit, env, &windowed)
        .context("--show needs a full chrome (chrome-headless-shell cannot show a window)")?;
    if !can_show(&chosen) {
        bail!(
            "{} cannot show a window; point --chrome or WITNESS_CHROME at a full chrome for --show",
            chosen.display()
        );
    }
    Ok(chosen)
}

fn can_show(p: &Path) -> bool {
    !p.file_name()
        .is_some_and(|n| n.to_string_lossy().contains("headless-shell"))
}

/// chrome writes "<port>\n<browser ws path>" to DevToolsActivePort in its profile dir
pub fn ws_url_from_active_port(contents: &str) -> Result<String> {
    let mut lines = contents.lines();
    let port: u16 = lines
        .next()
        .unwrap_or("")
        .trim()
        .parse()
        .context("DevToolsActivePort has no port")?;
    let path = lines
        .next()
        .map(str::trim)
        .filter(|p| p.starts_with('/'))
        .context("DevToolsActivePort has no path")?;
    Ok(format!("ws://127.0.0.1:{port}{path}"))
}

/// places chrome usually lives on this machine, in preference order
pub fn default_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    // headless shell first: smaller and faster than full chrome
    if let Some(home) = std::env::var_os("HOME") {
        let cache = Path::new(&home).join("Library/Caches/ms-playwright");
        if let Ok(entries) = std::fs::read_dir(&cache) {
            let mut shells: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("chromium_headless_shell"))
                })
                .collect();
            shells.sort();
            for dir in shells.iter().rev() {
                out.push(dir.join("chrome-headless-shell-mac-arm64/chrome-headless-shell"));
                out.push(dir.join("chrome-headless-shell-mac-x64/chrome-headless-shell"));
                out.push(dir.join("chrome-headless-shell-linux64/chrome-headless-shell"));
            }
        }
    }
    out.push(PathBuf::from(
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ));
    out.push(PathBuf::from("/usr/bin/google-chrome"));
    out.push(PathBuf::from("/usr/bin/chromium"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_port_file_becomes_a_localhost_ws_url() {
        let url = ws_url_from_active_port("53211\n/devtools/browser/abc-123\n").unwrap();
        assert_eq!(url, "ws://127.0.0.1:53211/devtools/browser/abc-123");
    }

    #[test]
    fn half_written_active_port_file_is_an_error() {
        assert!(ws_url_from_active_port("53211\n").is_err());
        assert!(ws_url_from_active_port("").is_err());
        assert!(ws_url_from_active_port("notaport\n/devtools/browser/x").is_err());
    }

    #[test]
    fn explicit_path_wins_then_env_then_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        let c = dir.path().join("c");
        for p in [&a, &b, &c] {
            std::fs::write(p, "").unwrap();
        }
        let cands = vec![dir.path().join("missing"), c.clone()];
        assert_eq!(find_chrome(Some(&a), Some(b.clone()), &cands).unwrap(), a);
        assert_eq!(find_chrome(None, Some(b.clone()), &cands).unwrap(), b);
        assert_eq!(find_chrome(None, None, &cands).unwrap(), c);
    }

    #[test]
    fn show_mode_skips_and_refuses_the_headless_shell() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("chrome-headless-shell");
        let chrome = dir.path().join("Google Chrome");
        std::fs::write(&shell, "").unwrap();
        std::fs::write(&chrome, "").unwrap();
        let cands = vec![shell.clone(), chrome.clone()];
        // invisible runs keep preferring the smaller headless shell
        assert_eq!(pick_chrome(None, None, &cands, false).unwrap(), shell);
        assert_eq!(pick_chrome(None, None, &cands, true).unwrap(), chrome);
        let err = pick_chrome(Some(&shell), None, &cands, true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("cannot show a window"), "{err}");
        let err = pick_chrome(None, Some(shell.clone()), &cands, true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("cannot show a window"), "{err}");
        assert!(pick_chrome(None, None, &[shell], true).is_err());
    }

    #[test]
    fn missing_explicit_path_is_an_error_not_a_fallback() {
        let err = find_chrome(Some(Path::new("/nope/chrome")), None, &[]).unwrap_err();
        assert!(err.to_string().contains("/nope/chrome"), "{err}");
        assert!(find_chrome(None, None, &[PathBuf::from("/nope")]).is_err());
    }
}
