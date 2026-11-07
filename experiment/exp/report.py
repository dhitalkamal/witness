"""turn result rows into counts and a markdown report.

unusable rows (broken archive copy, true version not on the page) are left
out of every count: they say nothing about the locator.
"""
import json
from collections import defaultdict
from pathlib import Path


def bucket(gap_days: int) -> str:
    if gap_days < 183:
        return "0-6 mo"
    if gap_days < 365:
        return "6-12 mo"
    if gap_days < 730:
        return "1-2 yr"
    return "2+ yr"


def summarize(rows, key) -> dict:
    out = defaultdict(lambda: {"n": 0, "ok": 0, "loud": 0, "silent": 0, "silent_caught": 0})
    for r in rows:
        if r["outcome"] == "unusable":
            continue
        s = out[key(r)]
        s["n"] += 1
        s[r["outcome"]] += 1
        if r["outcome"] == "silent" and r.get("caught"):
            s["silent_caught"] += 1
    return dict(out)


def _pct(part: int, whole: int) -> str:
    return f"{100 * part / whole:.0f}%" if whole else "-"


def _table(title: str, summary: dict, label: str) -> list[str]:
    lines = [f"## {title}", "", f"| {label} | replays | ok | loud | silent | silent caught by facts |",
             "|---|---|---|---|---|---|"]
    for k in sorted(summary, key=str):
        s = summary[k]
        name = " / ".join(k) if isinstance(k, tuple) else k
        lines.append(f"| {name} | {s['n']} | {_pct(s['ok'], s['n'])} | {_pct(s['loud'], s['n'])} | "
                     f"{_pct(s['silent'], s['n'])} ({s['silent']}) | {s['silent_caught']} of {s['silent']} |")
    return lines + [""]


def render(rows: list[dict], heading: str) -> str:
    usable = [r for r in rows if r["outcome"] != "unusable"]
    lines = [f"# {heading}", "",
             f"rows: {len(rows)}, usable: {len(usable)}, unusable (broken archive copies): {len(rows) - len(usable)}", ""]
    lines += _table("by locator kind", summarize(rows, lambda r: r["kind"]), "kind")
    lines += _table("by site and kind", summarize(rows, lambda r: (r["task"], r["kind"])), "site / kind")
    lines += _table("by time since recording (all kinds)", summarize(rows, lambda r: bucket(r["gap_days"])), "gap")
    silent = [r for r in usable if r["outcome"] == "silent"]
    if silent:
        lines += ["## silent failure examples", "", "| site | kind | recorded | replayed | got | truth | facts |",
                  "|---|---|---|---|---|---|---|"]
        for r in silent[:15]:
            failed = ", ".join(k for k, v in (r.get("facts") or {}).items() if not v) or "none failed"
            lines.append(f"| {r['task']} | {r['kind']} | {r['rec_ts'][:6]} | {r['ts'][:6]} | "
                         f"{r.get('value')} | {', '.join(r['accepted'])} | {failed} |")
    return "\n".join(lines) + "\n"


def load(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
