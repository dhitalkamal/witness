"""sort one replay into ok / loud / silent, and evaluate witness-style facts.

loud: the locator found nothing, so a script would crash.
silent: the locator found something but the value is wrong (or not a version
at all), and a naive script would still report success.
"""
import re

# a version is at least two dot-separated numbers; lone integers are skipped
_VERSION = re.compile(r"(?<![\w.])v?(\d+(?:\.\d+)+)(?![\w.]*\d)")


def extract_version(text: str | None) -> str | None:
    if not text:
        return None
    m = _VERSION.search(text)
    return m.group(1) if m else None


def classify(matched: bool, text: str | None, accepted: set[str]) -> tuple[str, str | None]:
    if not matched:
        return "loud", None
    value = extract_version(text)
    return ("ok" if value in accepted else "silent"), value


def _occurrences(value: str, page_text: str) -> int:
    # optional v prefix: packagist and github print versions as v13.40.0
    return len(re.findall(rf"(?<![\w.])v?{re.escape(value)}(?![\w]|\.\d)", page_text))


def visible(versions: set[str], page_text: str) -> bool:
    """usable page: the true version is shown somewhere, so a good locator could find it."""
    return any(_occurrences(v, page_text) for v in versions)


def facts(extracted: str | None, title: str, name: str, page_text: str) -> dict[str, bool]:
    """cheap checks a witness route could carry after a 'read version' step.

    format: the value looks like a version at all.
    identity: we are on the page for the right package.
    consistency: the value shows up at least twice on the page (header plus
    files list, sidebar, etc.), so it is not a one-off number like a
    dependency constraint.
    """
    return {
        "format": extracted is not None,
        "identity": name.lower() in (title or "").lower(),
        "consistency": extracted is not None and _occurrences(extracted, page_text) >= 2,
    }


def caught(f: dict[str, bool]) -> bool:
    return not all(f.values())
