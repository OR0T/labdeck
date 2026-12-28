import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../ui/app.js", import.meta.url), "utf8");
const html = readFileSync(new URL("../ui/index.html", import.meta.url), "utf8");

// Use the app's real markup and an idle tunnel. No server, credentials or WebView needed.
for (const hostname of ["localhost", "tauri.localhost"]) {
  test(`connection help and initial state on ${hostname}`, async () => {
    const foot = { textContent: html.match(/<footer class="foot">([\s\S]*?)<\/footer>/)[1] };
    const elements = new Map([...html.matchAll(/id="([^"]+)"/g)].map(([, id]) => [
      id, { addEventListener() {}, classList: { toggle() {}, add() {} } },
    ]));
    const document = {
      querySelector: selector => selector === ".foot" ? foot : null,
      getElementById: id => elements.get(id),
    };
    const window = {
      location: { hostname, hash: "" },
      __TAURI__: {
        event: { listen: async () => {} },
        core: { invoke: async name => name === "list_ssh_hosts" ? [] :
          { config: { remote_port: 8770 }, tunnel: { status: "idle" } } },
      },
    };
    runInNewContext(source, { document, window });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(elements.get("port-input").value, "8770");
    assert.equal(elements.get("btn-disconnect").disabled, true);
    assert.match(foot.textContent, hostname === "tauri.localhost" ? /Windows OpenSSH/ : /키체인/);
  });
}
