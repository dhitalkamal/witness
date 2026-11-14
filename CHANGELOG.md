# Changelog

## 0.1.0 - 2026-11-14

First release.

Check

- `witness check` checks a facts file against a page: url, visible text, form
  field value, and element facts (role and name, with checked, selected,
  disabled and expanded states and exact counts). Every fact is yes, no or
  unknown, and unknown never counts as a pass.
- Three ways to look: `--url` in witness's own throwaway Chrome, `--cdp` to
  read an agent's tab strictly read-only, and `--cdp --fresh` to reopen the
  tab's url in witness's own Chrome with that url's cookies, so the page shows
  what the server stored rather than what the tab merely shows.
- Waits for the page, including every iframe, to stop changing before reading.
- Native popups freeze a tab; check reports them as unknown at once instead of
  stalling, and never answers them.
- Receipts are JSON, never overwritten, and record what was seen.

Suggest

- `witness snapshot` and `witness suggest --since` propose facts for what a
  step changed; `--unlike` drops facts a sibling page also satisfies. Counts
  and relative times that change by themselves are skipped.

Replay

- `witness run route.toml` replays a learned route with no AI in the loop,
  checking facts after every step and stopping at the first step that is not
  all yes. It acts only on hosts in `allow_hosts`, only in a Chrome it started.
- Secrets come only from environment variables and are redacted everywhere.
- Covered buttons are not clicked, slow results are waited for, a value true
  only for a moment does not pass, and missing targets list what the page has.
- Native popups are answered as the route declares; an undeclared popup or one
  with another message is dismissed and fails the step.
- Targets inside iframes, from the same site or another, and targets without
  a name (role plus `near`).
- `--show` replays in a visible window, slowed down with each target lit up.

MCP

- `witness mcp` serves a `check` tool on stdio for AI agents, with facts from a
  file (independent) or inline (self-written), and the fresh look as an option.

Known limits

- Logins kept in localStorage instead of cookies do not carry over to a fresh
  look; a page reached by a form post cannot be reopened by url.
- macOS arm64 binary only; other platforms build from source.
