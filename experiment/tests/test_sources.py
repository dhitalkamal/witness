from datetime import datetime, timezone

from exp.sources import parse_github, parse_npm, parse_packagist, parse_pypi, parse_rubygems, truth_key


def test_truth_key_separates_fresh_live_fetches():
    assert truth_key("packagist", "laravel/framework") == "truth/packagist-laravel_framework.json"
    assert truth_key("pypi", "requests", tag="20261107") == "truth/pypi-requests-20261107.json"
from exp.wayback import parse_cdx, snapshot_time


def utc(*a):
    return datetime(*a, tzinfo=timezone.utc)


def test_parse_pypi_uses_first_upload_and_skips_empty_or_yanked():
    data = {"releases": {
        "1.0": [{"upload_time_iso_8601": "2024-01-02T00:00:00Z", "yanked": False},
                {"upload_time_iso_8601": "2024-01-01T00:00:00Z", "yanked": False}],
        "1.1": [],
        "1.2": [{"upload_time_iso_8601": "2024-02-01T00:00:00Z", "yanked": True}],
    }}
    rels = parse_pypi(data)
    assert [(r.version, r.at) for r in rels] == [("1.0", utc(2024, 1, 1))]


def test_parse_npm_skips_bookkeeping_keys():
    data = {"time": {"created": "2013-01-01T00:00:00Z", "modified": "2026-01-01T00:00:00Z",
                     "18.0.0": "2022-03-29T17:00:00.000Z"}}
    assert [r.version for r in parse_npm(data)] == ["18.0.0"]


def test_parse_rubygems_drops_prereleases():
    data = [{"number": "8.0.0", "created_at": "2024-11-07T00:00:00.000Z", "prerelease": False},
            {"number": "8.0.0.rc1", "created_at": "2024-10-01T00:00:00.000Z", "prerelease": True}]
    assert [r.version for r in parse_rubygems(data)] == ["8.0.0"]


def test_parse_packagist_reads_version_and_time():
    data = {"packages": {"laravel/framework": [
        {"version": "v11.0.0", "time": "2024-03-12T14:00:00+00:00"}]}}
    rels = parse_packagist(data, "laravel/framework")
    assert rels[0].version == "v11.0.0" and rels[0].at == utc(2024, 3, 12, 14)


def test_parse_github_skips_drafts_and_prereleases():
    data = [{"tag_name": "14.1.0", "published_at": "2024-01-01T00:00:00Z", "draft": False, "prerelease": False},
            {"tag_name": "15.0.0-beta", "published_at": "2024-02-01T00:00:00Z", "draft": False, "prerelease": True},
            {"tag_name": "x", "published_at": None, "draft": True, "prerelease": False}]
    assert [r.version for r in parse_github(data)] == ["14.1.0"]


def test_parse_cdx_skips_header_row():
    rows = [["timestamp"], ["20240101152411"], ["20240201213103"]]
    assert parse_cdx(rows) == ["20240101152411", "20240201213103"]


def test_snapshot_time_parses_wayback_timestamp():
    assert snapshot_time("20240101152411") == utc(2024, 1, 1, 15, 24, 11)
