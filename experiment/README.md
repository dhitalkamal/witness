# breakage experiment

Throwaway measurement code for witness. Not product code: it uses Playwright
only to get numbers fast. The product will talk to Chrome over its own CDP client.

## Question

When a recorded browser task is replayed later, how often does it break, and how
often does it break silently (finds something, reports success, value is wrong)?
Would simple witness-style facts catch the silent ones?

## Task

Read-only on five public sites: open a package page and read the version it
shows (pypi requests, npm react, rubygems rails, packagist laravel/framework,
github ripgrep). Ground truth comes from each registry's release api, so the
correct answer is known for any past date.

## Locator kinds compared

- css_path: codegen-style chain of up to 4 ancestors with classes.
- css_short: the leaf element's own selector only.
- fp: witness-style fingerprint (tag, id, classes of element, parent, grandparent),
  scored against every version-shaped element; refuses to guess when two
  candidates are close.

## Outcomes

- ok: found the true version.
- loud: found nothing, a script would crash.
- silent: found something that is not the true version.
- unusable: page copy is broken or blocked, the true version is not on it. Left
  out of all counts.

Facts checked on every match: format (looks like a version), identity (page
title names the package), consistency (value appears at least twice on the page).

## Runs

Time machine, using archived monthly copies from the Internet Archive:

    uv run python run_history.py --start-year 2020 --every 6

Records on every 6th monthly copy, replays on every later copy.

Live, on the real sites:

    uv run python run_live.py

The first run records day 0 and sets an end date 14 days out. Later runs replay
once per day. After the end date the script does nothing and prints how to
remove the daily job.

Report:

    uv run python report.py    # writes results/report.md

Tests:

    uv run pytest

## Daily job (macOS)

launchd/com.witness.live-experiment.plist runs run_live.py at 09:00 every day.
Install:

    # fill in this checkout's path, then install
    sed "s|__REPO__|$(cd .. && pwd)|g" launchd/com.witness.live-experiment.plist \
      > ~/Library/LaunchAgents/com.witness.live-experiment.plist
    launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.witness.live-experiment.plist

Remove (any time, and once the 14 days are over):

    launchctl bootout gui/$(id -u)/com.witness.live-experiment
    rm ~/Library/LaunchAgents/com.witness.live-experiment.plist

## Known limits

- one kind of task (read a version), five sites. Directional, not a census.
- archived copies are raw html with scripts off; pages that render the version
  only with javascript show up as unusable in the time machine.
- recording picks the first element showing the version inside main, a stand-in
  for a person pointing at it.
- headless Chrome is blocked by some sites (npm on day 0). That is recorded as a
  finding, not worked around.
