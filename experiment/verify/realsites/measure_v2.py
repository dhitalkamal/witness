"""measure suggestion quality on real sites: new rules vs the earlier run.

for each site: suggest on the page (plain, and --unlike a sibling page), check the
facts on the same page (should all hold) and on the sibling page (each pass there
means a fact that does not identify the page). throwaway measurement code.
usage (from the repo root): python3 experiment/verify/realsites/measure_v2.py
"""
import glob
import os
import re
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
WITNESS = os.path.join(REPO, "target", "debug", "witness")
OUT = os.path.join(REPO, "experiment", "results", "verify-realsites-v2")
SHELL = sorted(glob.glob(os.path.expanduser(
    "~/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-arm64/chrome-headless-shell")))[-1]

SITES = [
    ("github", "https://github.com/BurntSushi/ripgrep", "https://github.com/sharkdp/fd"),
    ("wiki", "https://en.wikipedia.org/wiki/Rust_(programming_language)", "https://en.wikipedia.org/wiki/Go_(programming_language)"),
    ("mdn", "https://developer.mozilla.org/en-US/docs/Web/HTML/Element/select", "https://developer.mozilla.org/en-US/docs/Web/HTML/Element/input"),
    ("hn", "https://news.ycombinator.com/", "https://news.ycombinator.com/newest"),
    ("docsrs", "https://docs.rs/regex/latest/regex/", "https://docs.rs/serde/latest/serde/"),
]
VOLATILE = re.compile(r"(?i)\d[\d.,]*\s*[km]?\s+(comments?|points?|languages?|stars?|forks?)\b|\bago\b")


class Chrome:
    def __init__(self, port, url):
        self.port = port
        self.p = subprocess.Popen([SHELL, "--headless=new", "--window-size=1280,900",
                                   f"--remote-debugging-port={port}", f"--user-data-dir={tempfile.mkdtemp()}", url],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(8)

    def cdp(self):
        return f"http://127.0.0.1:{self.port}"

    def close(self):
        self.p.kill()


def witness(*args):
    r = subprocess.run([WITNESS, *args], capture_output=True, text=True, timeout=180)
    return r.returncode, r.stdout, r.stderr


def verdicts(stderr):
    return [line.split()[0] for line in stderr.splitlines() if line.split() and line.split()[0] in ("yes", "no", "unknown")]


def main():
    os.makedirs(OUT, exist_ok=True)
    print(f"{'site':8} {'kind':7} {'facts':>5} {'same':>9} {'other-pass':>10} {'volatile':>8}")
    for i, (name, url, sibling) in enumerate(SITES):
        page, other = Chrome(9500 + 2 * i, url), Chrome(9501 + 2 * i, sibling)
        snap = os.path.join(OUT, f"{name}-other-{int(time.time())}.json")
        witness("snapshot", "--cdp", other.cdp(), "-o", snap)
        variants = {"old": open(os.path.join(HERE, f"{name}.toml")).read()}
        variants["new"] = witness("suggest", "--cdp", page.cdp())[1]
        variants["unlike"] = witness("suggest", "--cdp", page.cdp(), "--unlike", snap)[1]
        for kind, toml in variants.items():
            path = os.path.join(OUT, f"{name}-{kind}.toml")
            open(path, "w").write(toml)
            facts = toml.count("[[fact]]")
            same = verdicts(witness("check", path, "--cdp", page.cdp(), "--receipts", OUT)[2])
            # the url fact is meant to differ between pages; count only content facts there
            other_v = verdicts(witness("check", path, "--cdp", other.cdp(), "--receipts", OUT)[2])[1:]
            vol = len(VOLATILE.findall(toml))
            print(f"{name:8} {kind:7} {facts:5d} {same.count('yes'):>4}/{len(same):<4} {other_v.count('yes'):>10} {vol:>8}", flush=True)
        page.close()
        other.close()


if __name__ == "__main__":
    sys.exit(main())
