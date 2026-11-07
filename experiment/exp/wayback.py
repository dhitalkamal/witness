"""archived copies of a page from the internet archive.

snapshots(): one capture per month (cdx api, collapsed on yyyymm).
raw_html(): the capture exactly as served back then (id_ form, no archive
toolbar or link rewriting).
"""
import hashlib
from datetime import datetime, timezone

from .http import cached, cached_json


def parse_cdx(rows: list) -> list[str]:
    return [r[0] for r in rows[1:]]


def snapshot_time(ts: str) -> datetime:
    return datetime.strptime(ts, "%Y%m%d%H%M%S").replace(tzinfo=timezone.utc)


def _key(url: str) -> str:
    return hashlib.sha1(url.encode()).hexdigest()[:12]


def snapshots(url: str, start_year: int) -> list[str]:
    cdx = ("https://web.archive.org/cdx/search/cdx?output=json&fl=timestamp"
           f"&filter=statuscode:200&collapse=timestamp:6&from={start_year}&url={url}")
    return parse_cdx(cached_json(f"cdx/{_key(url)}-{start_year}.json", cdx))


def raw_html(url: str, ts: str) -> str:
    body = cached(f"html/{_key(url)}/{ts}.html", f"https://web.archive.org/web/{ts}id_/{url}")
    return body.decode("utf-8", errors="replace")
