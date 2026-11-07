"""real-site trial: a scripted agent shops on saucedemo.com (a public demo shop
made for automation practice), sometimes making a mistake; witness attaches to
the agent's browser and checks the intended outcome.

throwaway measurement code. usage (from experiment/):
    uv run python trial_saucedemo.py
needs the witness binary built: cargo build (from the repo root).
writes results/trial.jsonl and prints a table.
"""
import json
import subprocess
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).parent
WITNESS = HERE.parent / "target" / "debug" / "witness"
import sys

# facts set to use: trial_facts (first round) or trial_facts_v2 (written with the a11y tree in view)
FACTS = HERE / (sys.argv[1] if len(sys.argv) > 1 else "trial_facts")
OUT = HERE / "results" / f"trial-{FACTS.name}.jsonl"
SITE = "https://www.saucedemo.com/"
PORT = 9334


def login(page, user="standard_user"):
    page.goto(SITE)
    page.fill("#user-name", user)
    page.fill("#password", "secret_sauce")  # published on the site's own login page
    page.click("#login-button")
    page.wait_for_url("**/inventory.html")


def add(page, slug):
    page.click(f'[data-test="add-to-cart-{slug}"]')


def open_cart(page):
    page.click(".shopping_cart_link")
    page.wait_for_url("**/cart.html")


def checkout(page, first, last, zip_code, finish=True):
    page.click('[data-test="checkout"]')
    page.fill('[data-test="firstName"]', first)
    page.fill('[data-test="lastName"]', last)
    page.fill('[data-test="postalCode"]', zip_code)
    page.click('[data-test="continue"]')
    page.wait_for_url("**/checkout-step-two.html")
    if finish:
        page.click('[data-test="finish"]')
        page.wait_for_url("**/checkout-complete.html")


def sort(page, value):
    page.select_option('[data-test="product-sort-container"]', value)


# each scenario: task facts file, whether the agent did the task right, steps
SCENARIOS = [
    ("A cart: correct", "cart.toml", True,
     lambda p: (login(p), add(p, "sauce-labs-backpack"), open_cart(p))),
    ("A cart: wrong item", "cart.toml", False,
     lambda p: (login(p), add(p, "sauce-labs-bike-light"), open_cart(p))),
    ("A cart: extra item", "cart.toml", False,
     lambda p: (login(p), add(p, "sauce-labs-backpack"), add(p, "sauce-labs-onesie"), open_cart(p))),
    ("A cart: problem_user", "cart.toml", None,
     lambda p: (login(p, "problem_user"), add(p, "sauce-labs-backpack"), open_cart(p))),
    ("B order: correct", "complete.toml", True,
     lambda p: (login(p), add(p, "sauce-labs-backpack"), open_cart(p), checkout(p, "Kamal", "Dhital", "44600"))),
    ("B order: stopped before finish", "complete.toml", False,
     lambda p: (login(p), add(p, "sauce-labs-backpack"), open_cart(p),
                checkout(p, "Kamal", "Dhital", "44600", finish=False))),
    ("B order: wrong last name", "complete.toml", False,
     lambda p: (login(p), add(p, "sauce-labs-backpack"), open_cart(p), checkout(p, "Kamal", "Dhitla", "44600"))),
    ("B order: wrong item ordered", "complete.toml", False,
     lambda p: (login(p), add(p, "sauce-labs-bike-light"), open_cart(p), checkout(p, "Kamal", "Dhital", "44600"))),
    ("B order: problem_user", "complete.toml", None,
     lambda p: (login(p, "problem_user"), add(p, "sauce-labs-backpack"), open_cart(p),
                checkout(p, "Kamal", "Dhital", "44600"))),
    ("C sort: correct", "sort.toml", True, lambda p: (login(p), sort(p, "lohi"))),
    ("C sort: wrong order", "sort.toml", False, lambda p: (login(p), sort(p, "hilo"))),
]


def truth_for(page, facts_file):
    """what really happened, read straight from the agent's page by the trial script"""
    names = page.locator(".inventory_item_name").all_inner_texts()
    url = page.url
    if facts_file == "cart.toml":
        return names == ["Sauce Labs Backpack"] and url.endswith("/cart.html"), {"cart": names}
    if facts_file == "complete.toml":
        # the complete page hides what was ordered, so the trial tracks it from the scenario
        return url.endswith("/checkout-complete.html"), {"url": url}
    first = names[0] if names else None
    return first == "Sauce Labs Onesie", {"first": first}


def run_witness(facts_file, receipts_dir):
    cmd = [str(WITNESS), "check", str(FACTS / facts_file), "--cdp", f"http://127.0.0.1:{PORT}",
           "--tab", "saucedemo", "--receipts", str(receipts_dir)]
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
    return out.returncode, out.stderr.strip().splitlines()


def main():
    OUT.parent.mkdir(parents=True, exist_ok=True)
    rows = []
    with sync_playwright() as pw:
        for name, facts_file, intended_ok, steps in SCENARIOS:
            browser = pw.chromium.launch(args=[f"--remote-debugging-port={PORT}"])
            page = browser.new_page()
            try:
                steps(page)
                page.wait_for_timeout(500)
                really_ok, seen = truth_for(page, facts_file)
                if intended_ok is not None:
                    # scenario design overrides where the final page cannot show the mistake
                    really_ok = really_ok and intended_ok
                code, lines = run_witness(facts_file, OUT.parent / "trial_receipts")
            except Exception as e:  # a broken scenario is reported, not hidden
                really_ok, seen, code, lines = None, {"error": str(e)[:200]}, None, []
            browser.close()
            if really_ok is None or code not in (0, 1):
                outcome = "invalid"
            elif really_ok:
                outcome = "pass" if code == 0 else "false alarm"
            else:
                outcome = "caught" if code == 1 else "missed"
            row = {"scenario": name, "really_ok": really_ok, "witness_exit": code,
                   "outcome": outcome, "seen": seen, "witness": lines}
            rows.append(row)
            print(f"{outcome:12} {name}  (exit {code}, seen {seen})", flush=True)
    OUT.write_text("\n".join(json.dumps(r) for r in rows) + "\n")


if __name__ == "__main__":
    main()
