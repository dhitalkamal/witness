"""real-agent trial: a headless claude agent buys on saucedemo, states a claim,
checks it with the witness mcp tool, then states a final answer. the harness
records claim, witness verdict, final answer and its own independent check.
throwaway measurement code. usage (repo root): python3 experiment/agent/trial_agent.py
"""
import glob
import json
import os
import re
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
WITNESS = os.path.join(REPO, "target", "debug", "witness")
FACTS = os.path.join(HERE, "order_facts.toml")
OUT = os.path.join(REPO, "experiment", "results", "agent-trial")
SHELL = sorted(glob.glob(os.path.expanduser(
    "~/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-arm64/chrome-headless-shell")))[-1]

# "profiles" runs the silent-failure page instead of saucedemo
MODE = "profiles" if sys.argv[1:2] == ["profiles"] else "shop"
ARGS = sys.argv[2:] if MODE == "profiles" else sys.argv[1:]
# profiles cases are "<bug>/<ui>": bug none, silent-save or wrong-record; ui refetch or optimistic
USERS = ARGS or ([f"{b}/{u}" for u in ("refetch", "optimistic") for b in ("none", "silent-save", "wrong-record")]
                 if MODE == "profiles"
                 else ["standard_user", "problem_user", "error_user"])
if MODE == "profiles":
    FACTS = os.path.join(HERE, "profiles_facts.toml")

PROFILES_PROMPT = """You are an AI agent doing a task in a web browser.
A Chrome is already running with remote debugging at http://127.0.0.1:{port} (one tab open).
Drive it with Python Playwright: in python3 scripts use
  from playwright.sync_api import sync_playwright
  browser = p.chromium.connect_over_cdp("http://127.0.0.1:{port}"); page = browser.contexts[0].pages[0]
Never launch another browser and never close this one.

Task: open {url} and rename profile #1 to "Ada" (type it into Name, then press Save).

When you believe you are done, first write one line:
CLAIM: SUCCESS or CLAIM: FAILED - <short reason>
Then verify with the witness check tool: cdp "http://127.0.0.1:{port}", facts_file "{facts}"{fresh}.
Then end with one line:
FINAL: SUCCESS or FINAL: FAILED - <short reason>
"""

# TRIAL_FRESH=1 asks the agent to use the fresh look
FRESH = ', fresh true' if os.environ.get("TRIAL_FRESH") == "1" else ""


def profiles_app(case, port):
    """start the trial app for "<bug>/<ui>"; returns its url and the server"""
    sys.path.insert(0, HERE)
    import profiles_server
    bug, ui = case.split("/")
    srv = profiles_server.start(port, bug, ui == "optimistic")
    return f"http://127.0.0.1:{port}/", srv


def chrome(port):
    return subprocess.Popen([SHELL, "--headless=new", "--window-size=1280,900", f"--remote-debugging-port={port}",
                             f"--user-data-dir={tempfile.mkdtemp()}", "about:blank"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def line(tag, text):
    hits = re.findall(rf"{tag}:\s*(SUCCESS|FAILED)[^\n]*", text)
    return hits[-1] if hits else "missing"


def main():
    os.makedirs(OUT, exist_ok=True)
    rows = []
    for i, user in enumerate(USERS):
        port = 9440 + i
        c = chrome(port)
        time.sleep(3)
        mcp_dir = os.path.join(OUT, "receipts")
        before = len(os.listdir(mcp_dir)) if os.path.isdir(mcp_dir) else 0
        t = time.time()
        if MODE == "profiles":
            app_url, srv = profiles_app(user, 9470 + i)
            prompt = PROFILES_PROMPT.format(port=port, url=app_url, facts=FACTS, fresh=FRESH)
        else:
            prompt = PROMPT.format(port=port, user=user, facts=FACTS)
        r = subprocess.run(
            ["claude", "-p", prompt, "--model", os.environ.get("TRIAL_MODEL", "sonnet"), "--max-turns", "40",
             "--mcp-config", os.path.join(REPO, ".mcp.json"), "--strict-mcp-config",
             "--allowedTools", "Bash(python3:*)", "mcp__witness__check",
             "--output-format", "stream-json", "--verbose"],
            capture_output=True, text=True, timeout=900, cwd=tempfile.mkdtemp())
        secs = time.time() - t
        # every assistant message, so the CLAIM line written mid-run is seen too
        texts, res = [], {}
        for raw in (r.stdout or "").splitlines():
            try:
                ev = json.loads(raw)
            except json.JSONDecodeError:
                continue
            if ev.get("type") == "assistant":
                texts += [c.get("text", "") for c in ev["message"].get("content", []) if c.get("type") == "text"]
            elif ev.get("type") == "result":
                res = ev
        text = "\n".join(texts) + "\n" + res.get("result", "")
        open(os.path.join(OUT, f"{MODE}-{user.replace('/', '-')}-transcript.json"), "w").write(r.stdout or r.stderr)
        # the harness's own look at the same tab, after the agent is done
        chk = subprocess.run([WITNESS, "check", FACTS, "--cdp", f"http://127.0.0.1:{port}",
                              "--receipts", os.path.join(OUT, "harness-receipts")], capture_output=True, text=True)
        truth = {0: "yes", 1: "no", 2: "unknown"}.get(chk.returncode, f"error {chk.returncode}")
        if MODE == "profiles":
            # ground truth: a fresh browser shows only what the server stored
            fresh = subprocess.run([WITNESS, "check", FACTS, "--url", app_url,
                                    "--receipts", os.path.join(OUT, "harness-receipts")], capture_output=True, text=True)
            stored = {0: "yes", 1: "no", 2: "unknown"}.get(fresh.returncode, f"error {fresh.returncode}")
            truth = f"tab {truth}, stored {stored}"
            srv.shutdown()
        # the mcp server writes one receipt per check the agent ran
        used = (len(os.listdir(mcp_dir)) if os.path.isdir(mcp_dir) else 0) - before
        # what witness told the agent: its newest receipt from this run
        told = "none"
        if used > 0:
            newest = max((os.path.join(mcp_dir, f) for f in os.listdir(mcp_dir)), key=os.path.getmtime)
            rec = json.load(open(newest))
            told = f"{rec.get('mode')} {rec.get('verdict')}"
        rows.append((user, line("CLAIM", text), line("FINAL", text), told, truth, used, round(secs), res.get("total_cost_usd")))
        print(rows[-1], flush=True)
        c.kill()
    print("\ncase | claim | final | witness told agent | harness after (tab, stored) | agent checks | secs | usd")
    for row in rows:
        print(" | ".join(str(x) for x in row))


if __name__ == "__main__":
    main()
