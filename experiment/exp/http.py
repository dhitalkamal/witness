"""tiny http helper with an on-disk cache, so reruns never refetch."""
import gzip
import json
import time
import urllib.error
import urllib.request
from pathlib import Path

import brotli

CACHE = Path(__file__).resolve().parent.parent / "results" / "cache"
_UA = "witness-experiment/0.0 (research; low volume)"


def decode_body(body: bytes) -> bytes:
    """undo a content-encoding the archive passed through untouched.

    id_ captures come back exactly as the site served them, sometimes gzip or
    brotli. brotli has no magic bytes, so it is tried last and only kept if
    it decodes cleanly.
    """
    if body[:2] == b"\x1f\x8b":
        return gzip.decompress(body)
    try:
        return brotli.decompress(body)
    except brotli.error:
        return body


def fetch(url: str, retries: int = 3, timeout: int = 90) -> bytes:
    last = None
    for attempt in range(retries):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": _UA})
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return decode_body(r.read())
        except (urllib.error.URLError, TimeoutError) as e:
            last = e
            # the archive throttles; back off instead of hammering it
            time.sleep(5 * (attempt + 1))
    raise RuntimeError(f"fetch failed after {retries} tries: {url}: {last}")


def cached(key: str, url: str) -> bytes:
    path = CACHE / key
    if path.exists():
        # older cache files were written before decoding existed
        return decode_body(path.read_bytes())
    body = fetch(url)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body)
    # one uncached request per second at most, to stay polite to the archive
    time.sleep(1)
    return body


def cached_json(key: str, url: str):
    return json.loads(cached(key, url))
