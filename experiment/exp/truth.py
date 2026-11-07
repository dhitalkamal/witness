"""ground truth: which version a package page should show at a given moment.

rule "semver": highest stable version released so far (pypi, npm, rubygems,
packagist show it this way). rule "date": newest stable release by publish
time (github's "Latest" badge).
"""
from dataclasses import dataclass
from datetime import datetime, timedelta

from packaging.version import InvalidVersion, Version


@dataclass(frozen=True)
class Release:
    version: str
    at: datetime


def clean_version(raw: str) -> str:
    return raw.strip().lstrip("vV")


def _stable(raw: str) -> Version | None:
    # anything unparsable (npm canary tags, junk) is treated as not stable
    try:
        v = Version(clean_version(raw))
    except InvalidVersion:
        return None
    return None if v.is_prerelease or v.is_devrelease else v


def latest_at(releases: list[Release], t: datetime, rule: str = "semver") -> str | None:
    seen = [(r, v) for r in releases if r.at <= t and (v := _stable(r.version)) is not None]
    if not seen:
        return None
    if rule == "date":
        r, _ = max(seen, key=lambda rv: rv[0].at)
    else:
        r, _ = max(seen, key=lambda rv: rv[1])
    return clean_version(r.version)


def from_future(releases: list[Release], value: str, t: datetime, skew: timedelta = timedelta(days=1)) -> bool:
    """true when the page shows a version released after the snapshot's date.

    that cannot happen on a real page, so the archive copy carries the wrong
    date and the row says nothing about the locator.
    """
    times = [r.at for r in releases if clean_version(r.version) == value]
    return bool(times) and min(times) > t + skew


def accepted_versions(releases: list[Release], t: datetime, window: timedelta, rule: str = "semver") -> set[str]:
    """every version that was "latest" at some point in [t - window, t].

    archived and cached pages lag behind releases, so a page captured shortly
    after a release may still honestly show the previous version.
    """
    start = t - window
    moments = [start] + [r.at for r in releases if start < r.at <= t] + [t]
    return {v for m in moments if (v := latest_at(releases, m, rule)) is not None}
