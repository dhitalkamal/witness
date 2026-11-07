"""per-step trial: the scripted agent calls witness over mcp after every step.

same scenarios as trial_saucedemo.py, but checkout is checked three times
(form filled, order overview, complete) instead of only at the end.
throwaway measurement code. usage (from experiment/):
    uv run python trial_steps.py
needs the witness binary built: cargo build (from the repo root).
"""
import json
import subprocess
from pathlib import Path

from playwright.sync_api import sync_playwright

from trial_saucedemo import PORT, add, login, open_cart, sort

HERE = Path(__file__).parent
WITNESS = HERE.parent / "target" / "debug" / "witness"
import sys

# facts set: trial_facts_steps (hand-written) or trial_facts_golden (suggested by witness)
FACTS = HERE / (sys.argv[1] if len(sys.argv) > 1 else "trial_facts_steps")
RESULTS = HERE / "results"


class Witness:
    """minimal mcp client: one witness mcp process, one check call per step"""

    def __init__(self):
        self.p = subprocess.Popen([str(WITNESS), "mcp", "--receipts", str(RESULTS / "steps_receipts")],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.n = 0
        self.call("initialize", {"protocolVersion": "2025-11-25"})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def call(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        return json.loads(self.p.stdout.readline())

    def check(self, facts_file):
        r = self.call("tools/call", {"name": "check", "arguments": {
            "cdp": f"http://127.0.0.1:{PORT}", "tab": "saucedemo", "facts_file": str(FACTS / facts_file)}})
        res = r["result"]
        if res.get("isError"):
            return "error", res["content"][0]["text"]
        return res["structuredContent"]["verdict"], res["content"][0]["text"]

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=10)


def checkout_steps(page, w, log, first, last, zip_code, finish=True):
    page.click('[data-test="checkout"]')
    page.fill('[data-test="firstName"]', first)
    page.fill('[data-test="lastName"]', last)
    page.fill('[data-test="postalCode"]', zip_code)
    log.append(("form filled", *w.check("step_form.toml")))
    page.click('[data-test="continue"]')
    page.wait_for_url("**/checkout-step-two.html")
    log.append(("order overview", *w.check("step_overview.toml")))
    if finish:
        page.click('[data-test="finish"]')
        page.wait_for_url("**/checkout-complete.html")
    log.append(("final page", *w.check("complete.toml")))


def cart_steps(page, w, log, items):
    login(page)
    for slug in items:
        add(page, slug)
    open_cart(page)
    log.append(("cart", *w.check("cart.toml")))


def order(page, w, log, item, last="Dhital", finish=True):
    login(page)
    add(page, item)
    open_cart(page)
    checkout_steps(page, w, log, "Kamal", last, "44600", finish)


# (name, task done right?, steps)
SCENARIOS = [
    ("A cart: correct", True, lambda p, w, l: cart_steps(p, w, l, ["sauce-labs-backpack"])),
    ("A cart: wrong item", False, lambda p, w, l: cart_steps(p, w, l, ["sauce-labs-bike-light"])),
    ("A cart: extra item", False, lambda p, w, l: cart_steps(p, w, l, ["sauce-labs-backpack", "sauce-labs-onesie"])),
    ("B order: correct", True, lambda p, w, l: order(p, w, l, "sauce-labs-backpack")),
    ("B order: stopped before finish", False, lambda p, w, l: order(p, w, l, "sauce-labs-backpack", finish=False)),
    ("B order: wrong last name", False, lambda p, w, l: order(p, w, l, "sauce-labs-backpack", last="Dhitla")),
    ("B order: wrong item ordered", False, lambda p, w, l: order(p, w, l, "sauce-labs-bike-light")),
    ("C sort: correct", True, lambda p, w, l: (login(p), sort(p, "lohi"), l.append(("sorted", *w.check("sort.toml"))))),
    ("C sort: wrong order", False, lambda p, w, l: (login(p), sort(p, "hilo"), l.append(("sorted", *w.check("sort.toml"))))),
]


def main():
    RESULTS.mkdir(parents=True, exist_ok=True)
    w = Witness()
    rows = []
    with sync_playwright() as pw:
        for name, done_right, steps in SCENARIOS:
            browser = pw.chromium.launch(args=[f"--remote-debugging-port={PORT}"])
            page = browser.new_page()
            log = []
            try:
                steps(page, w, log)
            except Exception as e:  # reported, not hidden
                log.append(("scenario error", "error", str(e)[:150]))
            browser.close()
            verdicts = [v for _, v, _ in log]
            if "error" in verdicts:
                outcome = "invalid"
            elif done_right:
                outcome = "pass" if all(v == "yes" for v in verdicts) else "false alarm"
            else:
                outcome = "caught" if "no" in verdicts else "missed"
            first_no = next((step for step, v, _ in log if v == "no"), None)
            rows.append({"scenario": name, "outcome": outcome, "steps": log})
            print(f"{outcome:12} {name}" + (f"  (caught at: {first_no})" if first_no else ""), flush=True)
    w.close()
    (RESULTS / f"trial-steps-{FACTS.name}.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n")


if __name__ == "__main__":
    main()
