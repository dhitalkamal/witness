"""release histories from each registry's official api: the truth side."""
from datetime import datetime

from .http import cached_json
from .truth import Release


def _ts(s: str) -> datetime:
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def parse_pypi(data: dict) -> list[Release]:
    out = []
    for ver, files in data["releases"].items():
        live = [f for f in files if not f.get("yanked")]
        if live:
            out.append(Release(ver, min(_ts(f["upload_time_iso_8601"]) for f in live)))
    return out


def parse_npm(data: dict) -> list[Release]:
    return [Release(v, _ts(t)) for v, t in data["time"].items() if v not in ("created", "modified")]


def parse_rubygems(data: list) -> list[Release]:
    return [Release(d["number"], _ts(d["created_at"])) for d in data if not d.get("prerelease")]


def parse_packagist(data: dict, name: str) -> list[Release]:
    return [Release(d["version"], _ts(d["time"])) for d in data["packages"][name] if d.get("time")]


def parse_github(data: list) -> list[Release]:
    return [Release(d["tag_name"], _ts(d["published_at"]))
            for d in data if not d["draft"] and not d["prerelease"] and d["published_at"]]


def truth_key(source: str, name: str, tag: str = "") -> str:
    # live runs pass the date as tag so each day fetches fresh release data
    suffix = f"-{tag}" if tag else ""
    return f"truth/{source}-{name.replace('/', '_')}{suffix}.json"


def releases(source: str, name: str, tag: str = "") -> list[Release]:
    key = truth_key(source, name, tag)
    if source == "pypi":
        return parse_pypi(cached_json(key, f"https://pypi.org/pypi/{name}/json"))
    if source == "npm":
        return parse_npm(cached_json(key, f"https://registry.npmjs.org/{name}"))
    if source == "rubygems":
        return parse_rubygems(cached_json(key, f"https://rubygems.org/api/v1/versions/{name}.json"))
    if source == "packagist":
        return parse_packagist(cached_json(key, f"https://repo.packagist.org/p2/{name}.json"), name)
    if source == "github":
        # three pages of 100 cover every project used here; stays under the anonymous rate limit
        rows = []
        for page in (1, 2, 3):
            chunk = cached_json(f"{key}.p{page}", f"https://api.github.com/repos/{name}/releases?per_page=100&page={page}")
            rows += chunk
            if len(chunk) < 100:
                break
        return parse_github(rows)
    raise ValueError(f"unknown source {source}")
