from exp.report import bucket, summarize


def row(task, kind, outcome, gap=40, caught=None):
    r = {"task": task, "kind": kind, "outcome": outcome, "gap_days": gap}
    if caught is not None:
        r["caught"] = caught
    return r


def test_bucket_edges():
    assert bucket(0) == "0-6 mo"
    assert bucket(183) == "6-12 mo"
    assert bucket(365) == "1-2 yr"
    assert bucket(800) == "2+ yr"


def test_summarize_counts_and_skips_unusable():
    rows = [row("a", "fp", "ok"), row("a", "fp", "loud"), row("a", "fp", "unusable"),
            row("a", "fp", "silent", caught=True), row("a", "fp", "silent", caught=False)]
    s = summarize(rows, key=lambda r: (r["task"], r["kind"]))
    assert s[("a", "fp")] == {"n": 4, "ok": 1, "loud": 1, "silent": 2, "silent_caught": 1}


def test_summarize_groups_by_custom_key():
    rows = [row("a", "fp", "ok", gap=10), row("b", "fp", "loud", gap=400)]
    s = summarize(rows, key=lambda r: bucket(r["gap_days"]))
    assert s["0-6 mo"]["ok"] == 1 and s["1-2 yr"]["loud"] == 1
