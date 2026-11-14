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

Element facts can also ask for states and exact counts:

    element = { role = "checkbox", name = "Remember me", checked = true }
    element = { role = "tab", name = "Billing", selected = true }
    element = { role = "button", name = "Pay", disabled = false }
    element = { role = "row", count = 3 }
    element = { role = "listitem", name = "Backpack", count = 1 }

States are checked, selected, disabled and expanded (true or false); one
element must have all of them. A state the element does not report counts as
false, and a half-ticked ("mixed") checkbox is neither checked nor unchecked.
`count` is exact and counts elements in the listed states; `name` may be left
out only together with `count`. Names are compared with spaces collapsed, so
stray whitespace in a label does not matter.

## Commands

    witness check facts.toml --url https://example.com/orders/123
    witness check facts.toml --cdp http://127.0.0.1:9222 --tab orders

`--url` opens the page in a fresh throwaway Chrome. `--cdp` checks a tab in a
Chrome that is already running (for example an agent's), strictly read-only:
witness never navigates, clicks, types, or closes anything, and only connects
to 127.0.0.1, localhost or [::1]. `--tab` picks the tab by part of its url and
is required when several tabs are open.

    witness check facts.toml --cdp http://127.0.0.1:9222 --tab profile --fresh

Reading the agent's tab shows what that tab believes, and many apps update the
screen before the server has stored anything (optimistic updates): a failed
save can still show the new value. `--fresh` (MCP: `fresh: true`) reopens the
tab's url in witness's own throwaway Chrome, with the cookies the agent's
browser would send to that url, so the page is rebuilt from what the server
stored. Cookie values never reach receipts or `-v` logs. If the fresh load ends
on another url (a login page, an expired session, a page reached by a form
post) every fact is unknown, never no. Logins kept in localStorage instead of
cookies do not carry over.

Before checking, witness waits until the page has stopped changing (300 ms of
quiet, at most 5 s). If it never settles, or the tab moves to another url
during the check, a warning is printed; a url change makes the verdict unknown.

A native popup (alert, confirm, prompt) freezes the tab, so nothing can be read
while it is open. Check never answers popups: every fact is unknown, with the
popup's message when witness saw it open. A tab that was already frozen when
witness attached does not report its popup, so after 5 s without an answer the
check is unknown with a note that a popup may be open; the popup stays as it was.

Facts and replay targets reach into iframes, nested ones included, whether the
frame comes from the same site or another one (a payment widget, an embedded
editor). Chrome runs frames from another site in their own process; witness
starts Chrome with site isolation on, as desktop Chrome has it, so a route
meets the same frames it will meet in a real browser. The settle wait covers
every frame (a frame torn down mid-wait just counts as not settled), popups a
frame opens are handled like the page's own, and `suggest` reads frames too,
counting a frame's content only when its iframe sits in the page's main area.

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

Add `--unlike other.json`, a snapshot of a different page of the same site
(another product, another article), and every fact that also holds there is
dropped: what is left tells this page apart. On five real sites this took the
facts that also passed on a sibling page from up to 9 of 12 down to 0.
Suggestions skip site chrome outside the main area, popularity counts and
relative times ("89 comments", "3 hours ago"), and pin url facts to the host.

`snapshot` requires `-o` and never overwrites a file (snapshots hold page
text). `suggest` prints a facts file with a reason above each fact; keep what
must be true and delete the rest. Facts recorded from a correct run done by
the task giver are independent evidence for checking an agent later.

Known limit: text facts compare against rendered text, so a heading styled in
uppercase by CSS reads "SAVED" while its suggested fact says "Saved".

## Replay

    witness run route.toml --input user=kamal --input-env password=SHOP_PW

A route is a task as steps; each step does one thing and may list facts that
must hold right after it:

    name = "order backpack"
    start = "https://shop.example/"
    allow_hosts = ["shop.example"]       # witness acts nowhere else

    [inputs]
    user = {}
    password = { secret = true }         # only via --input-env, shown as ***

    [[step]]
    do = "type"
    target = { role = "textbox", name = "Password" }
    text = "{password}"

    [[step]]
    do = "click"
    target = { role = "button", name = "Add to cart", near = "Backpack" }
    expect = [ { element = { role = "button", name = "Cart, 1 items" } } ]

To watch a replay, add `--show`: it runs in a visible Chrome window (a full
Chrome, not the headless shell), pauses 0.8 s before each action with the
target highlighted, and keeps the final page up for a moment. `--slow-ms N`
changes the pause (0 for full speed).

Actions: goto, click, type, select, press (Enter, Tab, Escape). Targets use
role and accessible name, like facts. A control with no name (an input with
only text beside it) is targeted by role alone, `target = { role = "textbox",
near = "Phone" }`. `near` picks, among matching elements,
the one closest to that text, and witness stops rather than guess when that is
still not one element. The run stops at the first step that is not all yes and
writes one receipt for the whole route, with every secret replaced by ***.

After each action witness re-checks the step's facts every 250 ms until they
all hold, then checks once more after the page goes quiet (so a value that was
true only for a moment does not pass). A step waits up to 10 s by default;
set `wait = 30` (seconds) on slow steps. Before a click, witness checks what
is actually at that point on screen: if something covers the target, it
scrolls the target to the middle and looks again, and refuses the click
(unknown) if it is still covered, instead of clicking an ad by mistake. When a
target is missing, the message lists the same-role elements the page does have.
Chrome always runs at 1280x900, visible or not, so a route sees one layout.

Native popups (alert, confirm, prompt, leave-page warning) are answered by the
step whose action opens them:

    [[step]]
    do = "click"
    target = { role = "button", name = "Delete" }
    dialog = { answer = "accept", message = "Delete Report.pdf?" }
    expect = [{ text = "Deleted" }]

`answer` is accept or dismiss; `message` (optional) must match exactly;
`text` is typed into a prompt and may use inputs, secrets included. A popup the
step did not declare, or one with a different message, is dismissed (never
accepted) and fails the step with the popup's message as evidence; so does a
declared popup that never appears. Popups shown while the start page loads
count against step 1.

Replay only ever acts in a throwaway Chrome it started itself, never in an
attached one, and refuses any action while the page is on a host that is not in
`allow_hosts`. No AI is involved: a route replays the same way every time.

Exit codes as for check: 0 every step passed, 1 a step failed (a fact said no
or its target is gone), 2 unknown (ambiguous target, unreadable page),
3 witness could not or would not run.

## MCP

    witness mcp --receipts .witness/receipts

Runs an MCP server on stdio with one tool, `check`:
`{ cdp, tab?, fresh?, facts_file | facts }`. `fresh: true` is the fresh look
described under Commands. Facts from `facts_file` are reported as
`independent`; inline `facts` are `self-written` (the agent's own expectation,
not proof). Errors in a facts file are reported without its contents. The
receipt folder is set when the server starts, never by a tool call.

## Install

Needs Chrome or chrome-headless-shell (found automatically, or set
`WITNESS_CHROME`). From a release, unpack the macOS arm64 archive and put
`witness` on your PATH; from source:

    cargo install --path .

## Development

    cargo test     # integration tests need chrome or chrome-headless-shell

## License

MIT OR Apache-2.0, at your choice.
