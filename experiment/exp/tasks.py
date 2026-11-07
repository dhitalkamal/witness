"""the read-only tasks: open a package page, read the version it shows.

five different sites so one redesign does not dominate the numbers.
identity is the text expected in the page title (identity fact).
"""
from dataclasses import dataclass


@dataclass(frozen=True)
class Task:
    id: str
    url: str
    source: str
    name: str
    identity: str
    rule: str = "semver"


TASKS = [
    Task("pypi-requests", "https://pypi.org/project/requests/", "pypi", "requests", "requests"),
    Task("npm-react", "https://www.npmjs.com/package/react", "npm", "react", "react"),
    Task("rubygems-rails", "https://rubygems.org/gems/rails", "rubygems", "rails", "rails"),
    Task("packagist-laravel", "https://packagist.org/packages/laravel/framework", "packagist",
         "laravel/framework", "laravel/framework"),
    Task("github-ripgrep", "https://github.com/BurntSushi/ripgrep", "github", "BurntSushi/ripgrep",
         "ripgrep", rule="date"),
]

KINDS = ("css_path", "css_short", "fp")


def by_id(task_id: str) -> Task:
    return next(t for t in TASKS if t.id == task_id)
