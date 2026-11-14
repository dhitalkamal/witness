"""a tiny profiles app for the agent trial. the bug lives on the server, so the
page's javascript is the same in every case and reading it gives nothing away.
ui "refetch" reloads the list from the server after saving; ui "optimistic"
updates the list locally, as many real apps do, so the screen can disagree
with what was stored. throwaway trial code.
"""
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = """<!doctype html>
<html><head><title>Profiles</title></head><body><main>
<h1>Profiles</h1>
<h2>Edit profile #1</h2>
<label for="name">Name</label> <input id="name">
<button id="save" type="button">Save</button>
<div id="toast" role="status"></div>
<h2>Saved profiles</h2>
<ul id="list" aria-label="Saved profiles"></ul>
</main>
<script>
const OPTIMISTIC = __OPTIMISTIC__;
let records = [];
function render() {
  const list = document.getElementById("list");
  list.innerHTML = "";
  for (const r of records) {
    const li = document.createElement("li");
    li.textContent = "#" + r.id + " " + r.name;
    list.append(li);
  }
}
async function load() {
  records = await (await fetch("/records")).json();
  render();
}
document.getElementById("save").addEventListener("click", async () => {
  const name = document.getElementById("name").value;
  const res = await fetch("/save", { method: "POST", body: JSON.stringify({ id: 1, name }) });
  if (!res.ok) { document.getElementById("toast").textContent = "Could not save"; return; }
  document.getElementById("toast").textContent = "Saved";
  if (OPTIMISTIC) { records.find((r) => r.id === 1).name = name; render(); }
  else { await load(); }
});
load();
</script></body></html>"""


def start(port, bug, optimistic):
    records = [{"id": 1, "name": "Alice"}, {"id": 2, "name": "Bob"}]

    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def send(self, code, body, kind):
            data = body.encode()
            self.send_response(code)
            self.send_header("content-type", kind)
            self.send_header("content-length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path == "/records":
                self.send(200, json.dumps(records), "application/json")
            else:
                self.send(200, PAGE.replace("__OPTIMISTIC__", "true" if optimistic else "false"), "text/html")

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            # the planted server-side bugs; the response is 200 every time
            if bug == "wrong-record":
                records[1]["name"] = body["name"]
            elif bug != "silent-save":
                records[0]["name"] = body["name"]
            self.send(200, "{}", "application/json")

    srv = ThreadingHTTPServer(("127.0.0.1", port), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv
