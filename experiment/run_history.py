"""time machine run: record on an old snapshot, replay on every later one.

usage: uv run python run_history.py [--task ID] [--start-year 2020] [--every 6]
writes results/history.jsonl, one row per (recording, later snapshot, locator kind).
"""
import argparse
import json
import sys
from datetime import timedelta
from pathlib import Path

from exp.classify import caught, classify, facts, visible
from exp.dom import Dom, page_info_on, record_on, replay_on
from exp.sources import releases
from exp.tasks import KINDS, TASKS, by_id
from exp.truth import accepted_versions, from_future
from exp.wayback import raw_html, snapshot_time, snapshots

OUT = Path(__file__).parent / "results" / "history.jsonl"
WINDOW = timedelta(days=7)


class Snap:
    """one archived capture, loaded lazily and checked for usability once."""

    def __init__(self, task, ts, rels):
        self.task, self.ts, self.t = task, ts, snapshot_time(ts)
        self.accepted = accepted_versions(rels, self.t, WINDOW, task.rule)
        self._html, self.info, self.usable = None, None, None

    def html(self):
        if self._html is None:
            try:
                self._html = raw_html(self.task.url, self.ts)
            except RuntimeError as e:
                print(f"  skip {self.ts}: {e}", file=sys.stderr)
                self._html = ""
        return self._html

    def load(self, dom):
        dom._load(self.html())
        if self.info is None:
            self.info = page_info_on(dom.page)
            self.usable = bool(self.accepted) and bool(self._html) and visible(self.accepted, self.info["text"])
        return self.usable


def run_task(task, dom, start_year, every, out):
    rels = releases(task.source, task.name)
    snaps = [Snap(task, ts, rels) for ts in snapshots(task.url, start_year)]
    print(f"{task.id}: {len(snaps)} monthly snapshots, {len(rels)} releases", flush=True)
    rows = 0
    for i in range(0, len(snaps), every):
        src = snaps[i]
        if not src.load(dom):
            print(f"  record {src.ts}: unusable snapshot", flush=True)
            continue
        rec = record_on(dom.page, sorted(src.accepted))
        if rec is None:
            print(f"  record {src.ts}: version element not found", flush=True)
            continue
        for dst in snaps[i + 1:]:
            usable = dst.load(dom)
            for kind in KINDS:
                row = {"task": task.id, "rec_ts": src.ts, "ts": dst.ts, "kind": kind,
                       "gap_days": (dst.t - src.t).days, "accepted": sorted(dst.accepted)}
                if not usable:
                    row["outcome"] = "unusable"
                else:
                    res = replay_on(dom.page, kind, rec)
                    outcome, value = classify(res["matched"], res.get("text"), dst.accepted)
                    row.update(outcome=outcome, value=value, reason=res.get("reason"), score=res.get("score"))
                    if outcome == "silent" and value and from_future(rels, value, dst.t):
                        row.update(outcome="unusable", reason="archive copy newer than its date")
                    elif res["matched"]:
                        f = facts(value, dst.info["title"], task.identity, dst.info["text"])
                        row.update(facts=f, caught=caught(f))
                out.write(json.dumps(row) + "\n")
                rows += 1
        print(f"  record {src.ts}: done", flush=True)
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--task")
    ap.add_argument("--start-year", type=int, default=2020)
    ap.add_argument("--every", type=int, default=6, help="record on every Nth monthly snapshot")
    a = ap.parse_args()
    tasks = [by_id(a.task)] if a.task else TASKS
    OUT.parent.mkdir(parents=True, exist_ok=True)
    mode = "a" if a.task else "w"
    with Dom() as dom, OUT.open(mode) as out:
        for task in tasks:
            print(f"{task.id}: {run_task(task, dom, a.start_year, a.every, out)} rows", flush=True)


if __name__ == "__main__":
    main()
