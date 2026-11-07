"""write results/report.md from history.jsonl (and live.jsonl when present)."""
from pathlib import Path

from exp.report import load, render

RES = Path(__file__).parent / "results"


def main():
    parts = []
    hist = RES / "history.jsonl"
    if hist.exists():
        parts.append(render(load(hist), "time machine: record on an old snapshot, replay on later ones"))
    live = RES / "live.jsonl"
    if live.exists():
        parts.append(render(load(live), "live: record on day 0, replay daily on the real sites"))
    out = RES / "report.md"
    out.write_text("\n".join(parts))
    print(out.read_text())


if __name__ == "__main__":
    main()
