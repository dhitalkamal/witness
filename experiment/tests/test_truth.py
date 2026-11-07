from datetime import datetime, timedelta, timezone

from exp.truth import Release, accepted_versions, clean_version, from_future, latest_at


def test_from_future_flags_versions_released_after_the_snapshot():
    # an archive copy dated day 11 that shows 2.0.0 (released day 20) is mislabelled
    assert from_future(RELS, "2.0.0", at(11))
    assert not from_future(RELS, "1.1.0", at(11))


def test_from_future_ignores_unknown_values_and_small_clock_skew():
    assert not from_future(RELS, "13.0", at(11))
    assert not from_future(RELS, "2.0.0", at(19) + timedelta(hours=23))


def at(day):
    return datetime(2024, 1, day, tzinfo=timezone.utc)


RELS = [
    Release("1.0.0", at(1)),
    Release("1.1.0", at(10)),
    Release("2.0.0rc1", at(12)),  # prerelease, never "latest"
    Release("2.0.0", at(20)),
    Release("1.1.1", at(25)),  # backport after 2.0.0, lower version
]


def test_clean_version_strips_v_prefix_and_space():
    assert clean_version(" v13.40.0 ") == "13.40.0"


def test_latest_at_ignores_future_and_prereleases():
    assert latest_at(RELS, at(11)) == "1.1.0"
    assert latest_at(RELS, at(13)) == "1.1.0"


def test_latest_at_semver_rule_keeps_highest_after_backport():
    assert latest_at(RELS, at(26)) == "2.0.0"


def test_latest_at_date_rule_takes_newest_stable():
    assert latest_at(RELS, at(26), rule="date") == "1.1.1"


def test_latest_at_before_first_release_is_none():
    assert latest_at(RELS, datetime(2023, 1, 1, tzinfo=timezone.utc)) is None


def test_invalid_versions_are_ignored():
    rels = RELS + [Release("19.0.0-canary-abc", at(21)), Release("garbage", at(21))]
    assert latest_at(rels, at(22)) == "2.0.0"


def test_accepted_versions_covers_cache_window():
    # a page archived on day 21 may still show the version from just before day 20
    got = accepted_versions(RELS, at(21), window=timedelta(days=7))
    assert got == {"1.1.0", "2.0.0"}


def test_accepted_versions_without_release_in_window():
    assert accepted_versions(RELS, at(18), window=timedelta(days=2)) == {"1.1.0"}
