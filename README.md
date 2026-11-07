# witness

Checks facts about a web page and writes a receipt with the evidence.

## Usage

    witness check facts.toml --url https://example.com/orders/123

facts.toml:

    [[fact]]
    url = "/orders/\\d+$"          # regex on the final url

    [[fact]]
    text = "Order submitted"        # visible text

    [[fact]]
    field = "Name"                  # form field by its label
    value = "Kamal"

    [[fact]]
    element = { role = "button", name = "Pay" }

    [[fact]]
    text = "Error"
    not = true                      # must NOT be on the page

Exit codes: 0 every fact yes, 1 any fact no, 2 some unknown and none no,
3 witness could not run (bad arguments, bad facts file, chrome or page failed).

Receipts go to `.witness/receipts/` (snippets and a dom hash, never the full page).

Options: `--chrome <path>` or `WITNESS_CHROME`, `--settle-ms` (default 500),
`--receipts <dir>`, `-v` to log devtools traffic.

## Development

    cargo test     # integration tests need chrome or chrome-headless-shell
