"""python side of the locator strategies in dom.js.

Dom loads archived html with page scripts off and all network blocked, so a
replay only ever sees the captured markup. The *_on helpers also work on a
live page for the daily runs.
"""
from pathlib import Path

from playwright.sync_api import Page, sync_playwright

_JS = Path(__file__).with_name("dom.js").read_text()


def _call(page: Page, fn: str, *args):
    return page.evaluate(f"(args) => {{ {_JS}\n return __exp.{fn}(...args); }}", list(args))


def record_on(page: Page, versions: list[str]) -> dict | None:
    return _call(page, "record", versions)


def replay_on(page: Page, kind: str, rec: dict) -> dict:
    return _call(page, "replay", kind, rec)


def page_info_on(page: Page) -> dict:
    return _call(page, "pageInfo")


class Dom:
    def __enter__(self):
        self._pw = sync_playwright().start()
        self._browser = self._pw.chromium.launch()
        ctx = self._browser.new_context(java_script_enabled=False)
        ctx.route("**/*", lambda route: route.abort())
        self.page = ctx.new_page()
        return self

    def __exit__(self, *exc):
        self._browser.close()
        self._pw.stop()

    def _load(self, html: str):
        self.page.set_content(html, wait_until="domcontentloaded")

    def record(self, html: str, versions: list[str]) -> dict | None:
        self._load(html)
        return record_on(self.page, versions)

    def replay(self, html: str, kind: str, rec: dict) -> dict:
        self._load(html)
        return replay_on(self.page, kind, rec)

    def page_info(self, html: str) -> dict:
        self._load(html)
        return page_info_on(self.page)
