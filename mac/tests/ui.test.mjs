// The connection screen (mac/ui/app.js) in a stand-in for its page and for Tauri: `npm test` in mac/.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const script = readFileSync(new URL("../ui/app.js", import.meta.url), "utf8");

const element = () => ({ value: "", textContent: "", className: "", classList: { toggle() {}, add() {}, remove() {} }, appendChild() {}, addEventListener() {} });

/** The screen once it has started: its elements by id, and `tell` for a change of the tunnel. */
async function screen(state) {
  const elements = {};
  let heard;
  const document = { getElementById: (id) => (elements[id] ??= element()), createElement: element };
  const core = { invoke: async (command) => (command === "get_state" ? state : []) };
  const event = { listen: async (_name, handler) => void (heard = handler) };
  const window = { __TAURI__: { core, event }, location: { hash: "" } };
  vm.runInNewContext(script, { window, document });
  await new Promise((done) => setTimeout(done, 10));
  return { elements, tell: (payload) => heard({ payload }) };
}

const state = (status, remote_port = 8770) => ({ config: { host: "lab", remote_port }, tunnel: { status, host: "lab", remote_port, message: status } });

test("a port being typed stays while the app keeps trying to connect", async () => {
  const { elements, tell } = await screen(state("connecting"));
  const port = elements["port-input"];
  assert.equal(port.value, "8770");
  port.value = "9000";
  tell(state("reconnecting"));
  assert.equal(port.value, "9000");
  // Another port chosen elsewhere is shown.
  tell(state("connecting", 8800));
  assert.equal(port.value, "8800");
});
