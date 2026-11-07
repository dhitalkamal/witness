# witness

Checks facts about a web page in Chrome and writes a receipt with the evidence.
Talks to Chrome over the DevTools protocol directly; no Playwright.

## Facts

    [[fact]]
    url = "/orders/\\d+([?#].*)?$"   # regex on the page url

    [[fact]]
    text = "Order submitted"        # visible text

    [[fact]]
    field = "Name"                  # form field by its label
    value = "Kamal"

    [[fact]]
    element = { role = "button", name = "Cart, 1 items" }

    [[fact]]
    text = "Error"
    not = true                      # must NOT be on the page

Each fact is yes, no, or unknown. Unknown means witness could not look (page
error, unreadable answer, a password field, two fields with the same label);
it never counts as a pass, not even with `not = true`. Empty values are
rejected because they would match anything.

An `element` fact means "at least one such element exists". A `field` fact with
two fields of the same label is unknown: witness will not pick one.

## Commands

    witness check facts.toml --url https://example.com/orders/123
    witness check facts.toml --cdp http://127.0.0.1:9222 --tab orders

`--url` opens the page in a fresh throwaway Chrome. `--cdp` checks a tab in a
Chrome that is already running (for example an agent's), strictly read-only:
witness never navigates, clicks, types, or closes anything, and only connects
to 127.0.0.1, localhost or [::1]. `--tab` picks the tab by part of its url and
is required when several tabs are open.

Before checking, witness waits until the page has stopped changing (300 ms of
quiet, at most 5 s). If it never settles, or the tab moves to another url
during the check, a warning is printed; a url change makes the verdict unknown.

Exit codes: 0 every fact yes, 1 any fact no, 2 some unknown and none no,
3 witness could not run (bad arguments, bad facts file, chrome or page failed).

Receipts go to `.witness/receipts/` (snippets and a dom hash, never the full
page). Options: `--chrome <path>` or `WITNESS_CHROME`, `--settle-ms`,
`--receipts <dir>`, `-v` to log devtools traffic.

## Suggesting facts (golden run)

Do the task correctly once and let witness propose the facts for each step:

    witness snapshot --cdp http://127.0.0.1:9222 --tab shop -o before.json
    # ... do the step ...
    witness suggest --cdp http://127.0.0.1:9222 --tab shop --since before.json > step.toml

`snapshot` requires `-o` and never overwrites a file (snapshots hold page
text). `suggest` prints a facts file with a reason above each fact; keep what
must be true and delete the rest. Facts recorded from a correct run done by
the task giver are independent evidence for checking an agent later.

Known limit: text facts compare against rendered text, so a heading styled in
uppercase by CSS reads "SAVED" while its suggested fact says "Saved".

## MCP

    witness mcp --receipts .witness/receipts

Runs an MCP server on stdio with one tool, `check`:
`{ cdp, tab?, facts_file | facts }`. Facts from `facts_file` are reported as
`independent`; inline `facts` are `self-written` (the agent's own expectation,
not proof). Errors in a facts file are reported without its contents. The
receipt folder is set when the server starts, never by a tool call.

## Development

    cargo test     # integration tests need chrome or chrome-headless-shell
