"""record on one version of a fake page, replay on a changed version."""
import pytest

from exp.dom import Dom

V1 = """<html><head><title>demo - Registry</title></head><body>
<main><div class="header"><h1 class="pkg-name">demo 1.2.0</h1></div>
<p>Files for demo 1.2.0</p></main></body></html>"""

# same layout, header class renamed by a redesign
V2_RENAMED = """<html><head><title>demo - Registry</title></head><body>
<main><div class="header"><h1 class="project-name">demo 1.3.0</h1></div>
<p>Files for demo 1.3.0</p></main></body></html>"""

# header gone, a dependency constraint now sits in an h1 with the old class
V3_DECOY = """<html><head><title>demo - Registry</title></head><body>
<main><div class="header"><h1 class="pkg-name">needs python &gt;= 3.8.1</h1></div>
<section><span class="ver">1.4.0</span></section><p>Files for demo 1.4.0</p></main></body></html>"""


@pytest.fixture(scope="module")
def dom():
    with Dom() as d:
        yield d


def test_record_finds_version_element(dom):
    rec = dom.record(V1, ["1.2.0"])
    assert rec is not None
    assert "pkg-name" in rec["css_path"]
    assert rec["css_short"] == "h1.pkg-name"
    assert rec["fp"]["tag"] == "h1"


def test_record_none_when_version_absent(dom):
    assert dom.record(V1, ["9.9.9"]) is None


def test_replay_same_page_all_strategies_match(dom):
    rec = dom.record(V1, ["1.2.0"])
    for kind in ("css_path", "css_short", "fp"):
        out = dom.replay(V1, kind, rec)
        assert out["matched"], kind
        assert "1.2.0" in out["text"]


def test_renamed_class_breaks_css_but_not_fingerprint(dom):
    rec = dom.record(V1, ["1.2.0"])
    assert not dom.replay(V2_RENAMED, "css_short", rec)["matched"]
    fp = dom.replay(V2_RENAMED, "fp", rec)
    assert fp["matched"] and "1.3.0" in fp["text"]


def test_decoy_fools_css_silently(dom):
    rec = dom.record(V1, ["1.2.0"])
    out = dom.replay(V3_DECOY, "css_short", rec)
    # css still matches the old h1, which now holds the wrong number
    assert out["matched"] and "3.8.1" in out["text"]


def test_page_info_returns_title_and_text(dom):
    info = dom.page_info(V1)
    assert info["title"] == "demo - Registry"
    assert "Files for demo 1.2.0" in info["text"]
