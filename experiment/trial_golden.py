"""golden run: do each saucedemo task right once, let witness suggest the facts
for every step, and save them untouched as trial_facts_golden/*.toml.
then run: uv run python trial_steps.py trial_facts_golden

throwaway measurement code. usage (from experiment/):
    uv run python trial_golden.py
"""
import subprocess
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

from trial_saucedemo import PORT, add, login, open_cart, sort

HERE = Path(__file__).parent
WITNESS = HERE.parent / "target" / "debug" / "witness"
OUT = HERE / "trial_facts_golden"
# snapshots hold page text; keep them in the git-ignored results folder, one dir per run
SNAPS = HERE / "results" / "golden_snaps" / time.strftime("%Y%m%d-%H%M%S")
CDP = ["--cdp", f"http://127.0.0.1:{PORT}", "--tab", "saucedemo"]


def witness(*args):
    out = subprocess.run([str(WITNESS), *args], capture_output=True, text=True, timeout=120)
    if out.returncode != 0:
        raise RuntimeError(f"witness {args[0]} failed: {out.stderr.strip()}")
    return out.stdout


class Step:
    """snapshot before, run the action, save witness's suggestions after"""

    def __init__(self, name):
        self.name = name

    def __enter__(self):
        self.before = SNAPS / f"{self.name}.json"
        witness("snapshot", *CDP, "-o", str(self.before))
        return self

    def __exit__(self, kind, *_):
        if kind is None:
            (OUT / f"{self.name}.toml").write_text(witness("suggest", *CDP, "--since", str(self.before)))


def golden(pw, flow):
    browser = pw.chromium.launch(args=[f"--remote-debugging-port={PORT}"])
    try:
        flow(browser.new_page())
    finally:
        browser.close()


def cart_flow(p):
    login(p)
    with Step("cart"):
        add(p, "sauce-labs-backpack")
        open_cart(p)


def order_flow(p):
    login(p)
    add(p, "sauce-labs-backpack")
    open_cart(p)
    with Step("step_form"):
        p.click('[data-test="checkout"]')
        p.fill('[data-test="firstName"]', "Kamal")
        p.fill('[data-test="lastName"]', "Dhital")
        p.fill('[data-test="postalCode"]', "44600")
    with Step("step_overview"):
        p.click('[data-test="continue"]')
        p.wait_for_url("**/checkout-step-two.html")
    with Step("complete"):
        p.click('[data-test="finish"]')
        p.wait_for_url("**/checkout-complete.html")


def sort_flow(p):
    login(p)
    with Step("sort"):
        sort(p, "lohi")


def main():
    OUT.mkdir(exist_ok=True)
    SNAPS.mkdir(parents=True)
    with sync_playwright() as pw:
        for flow in (cart_flow, order_flow, sort_flow):
            golden(pw, flow)
    for f in sorted(OUT.glob("*.toml")):
        facts = f.read_text().count("[[fact]]")
        print(f"{f.name}: {facts} suggested facts")


if __name__ == "__main__":
    main()
