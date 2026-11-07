"""live run: record today's locators on day 0, replay them once a day.

usage: uv run python run_live.py
first run records and sets an end date 14 days out (results/live_state.json).
every run appends to results/live.jsonl. after the end date it does nothing
and prints how to remove the daily job, so the schedule cannot run forever.
"""
import json
from datetime import datetime, timedelta, timezone
from pathlib import Path

from playwright.sync_api import sync_playwright

from exp.classify import caught, classify, facts, visible
from exp.dom import page_info_on, record_on, replay_on
from exp.sources import releases
from exp.tasks import KINDS, TASKS
from exp.truth import accepted_versions

RES = Path(__file__).parent / "results"
STATE = RES / "live_state.json"
OUT = RES / "live.jsonl"
DAYS = 14
LABEL = "com.witness.live-experiment"


def stamp(t: datetime) -> str:
    return t.strftime("%Y%m%d%H%M%S")


def load_state(now: datetime) -> dict:
    if STATE.exists():
        return json.loads(STATE.read_text())
    return {"day0": stamp(now), "end": stamp(now + timedelta(days=DAYS)), "recordings": {}}


def visit(page, task, now):
    """open the live page; returns (info, accepted, reason) where reason means unusable."""
    rels = releases(task.source, task.name, tag=now.strftime("%Y%m%d"))
    accepted = accepted_versions(rels, now, timedelta(days=7), task.rule)
    try:
        page.goto(task.url, wait_until="load", timeout=60000)
        page.wait_for_timeout(1500)
    except Exception as e:  # network trouble is recorded, not fatal
        return None, accepted, f"load failed: {type(e).__name__}"
    info = page_info_on(page)
    if "just a moment" in info["title"].lower():
        return info, accepted, "blocked by bot check"
    if not visible(accepted, info["text"]):
        return info, accepted, "true version not on page"
    return info, accepted, None


def main():
    now = datetime.now(timezone.utc)
    state = load_state(now)
    if stamp(now) > state["end"]:
        print(f"live experiment ended {state['end'][:8]}. remove the daily job with:\n"
              f"  launchctl bootout gui/$(id -u)/{LABEL}")
        return
    RES.mkdir(parents=True, exist_ok=True)
    day0 = datetime.strptime(state["day0"], "%Y%m%d%H%M%S").replace(tzinfo=timezone.utc)
    with sync_playwright() as p, OUT.open("a") as out:
        browser = p.chromium.launch()
        page = browser.new_page()
        for task in TASKS:
            info, accepted, reason = visit(page, task, now)
            rec = state["recordings"].get(task.id)
            if rec is None and reason is None:
                rec = record_on(page, sorted(accepted))
                if rec:
                    state["recordings"][task.id] = rec
            for kind in KINDS:
                row = {"task": task.id, "rec_ts": state["day0"], "ts": stamp(now), "kind": kind,
                       "gap_days": (now - day0).days, "accepted": sorted(accepted)}
                if reason or rec is None:
                    row.update(outcome="unusable", reason=reason or "no recording")
                else:
                    res = replay_on(page, kind, rec)
                    outcome, value = classify(res["matched"], res.get("text"), accepted)
                    row.update(outcome=outcome, value=value, reason=res.get("reason"), score=res.get("score"))
                    if res["matched"]:
                        f = facts(value, info["title"], task.identity, info["text"])
                        row.update(facts=f, caught=caught(f))
                out.write(json.dumps(row) + "\n")
            print(f"{task.id}: {reason or 'ok to measure'}", flush=True)
        browser.close()
    STATE.write_text(json.dumps(state, indent=2))
    print(f"live run done, day {(now - day0).days} of {DAYS}")


if __name__ == "__main__":
    main()
