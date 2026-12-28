import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../ui/app.js", import.meta.url), "utf8");
const html = readFileSync(new URL("../ui/index.html", import.meta.url), "utf8");

function windowsScreen(check = async () => ({state:"running", port:8770}), hosts = []) {
  const events = {}, calls = [];
  const elements = new Map([...html.matchAll(/id="([^"]+)"/g)].map(([, id]) => [
    id, { value: "", dataset: {}, classList: { toggle() {}, add() {}, remove() {} }, focus() {},
      appendChild(child) { (this.children ??= []).push(child); },
      addEventListener(type, fn) { events[id + ":" + type] = fn; } },
  ]));
  const state = { config: { host: "example", remote_port: 9001 }, tunnel: { status: "idle" } };
  const document = {
    createElement: () => ({classList:{toggle(){}}, appendChild() {}, addEventListener(){}, setAttribute() {}}),
    body: { classList: { add() {} } },
    querySelector: () => ({}), getElementById: id => elements.get(id),
  };
  const window = {
    location: { hostname: "tauri.localhost", hash: "" },
    __TAURI__: {
      event: { listen: async (name, fn) => { events[name] = fn; } },
      core: { invoke: async (name, args) => {
        if (name === "list_ssh_hosts") return hosts;
        if (name !== "get_state") calls.push({ name, args });
        if (name === "check_windows_server") return check(args);
        return state;
      } },
    },
  };
  runInNewContext(source, { document, window });
  return { events, calls, state, get: id => elements.get(id) };
}

for (const [action, label] of [["install", "설치하고 실행"], ["start", "서버 실행"]]) {
  test("Windows requires an explicit " + action + " on the checked account", async () => {
    const { events, calls, get } = windowsScreen(async ({operation}) =>
      operation === "check" ? {state:"available",action,account:"researcher"} : {state:"running",port:9001});
    await new Promise(resolve => setImmediate(resolve));
    await events["btn-check:click"]();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].args.operation, "check");
    assert.equal(get("btn-setup").textContent, label);
    assert.match(get("check-result").textContent, /researcher/);
    assert.equal(get("btn-connect").hidden, true);
    const first = events["btn-setup:click"]();
    events["btn-setup:click"]();
    events["manual-form:submit"]({preventDefault() {}});
    assert.equal(get("host-input").disabled, true);
    await first;
    assert.deepEqual(calls.map(c => c.args.operation), ["check",action]);
    assert.equal(get("btn-setup").hidden, true);
    assert.equal(get("btn-connect").hidden, false);
    assert.equal(get("port-input").disabled, false);
    assert.match(get("check-result").textContent, /9001/);
  });
}

test("editing a host or port invalidates an installation offer", async () => {
  const {events,calls,get} = windowsScreen(async () => ({state:"available",action:"install",account:"reader"}));
  await new Promise(resolve => setImmediate(resolve));
  for (const id of ["host-input","port-input"]) {
    await events["btn-check:click"]();
    events[id+":input"]();
    assert.equal(get("btn-setup").hidden, true);
    await events["btn-setup:click"]();
  }
  assert.deepEqual(calls.map(c => c.args.operation), ["check","check"]);
});

test("a failed download returns to check without reconnecting or implicitly retrying", async () => {
  const {events,calls,get} = windowsScreen(async ({operation}) => {
    if (operation === "check") return {state:"available",action:"install",account:"reader"};
    throw "체크섬 오류";
  });
  await new Promise(resolve => setImmediate(resolve));
  await events["btn-check:click"]();
  await events["btn-setup:click"]();
  assert.match(get("check-result").textContent, /체크섬 오류/);
  assert.equal(get("btn-check").disabled, false);
  assert.equal(get("btn-setup").hidden, true);
  assert.equal(calls.length, 2);
});

test("tunnel status changes and typing do not replace the SSH host buttons", async () => {
  const {events, state, get} = windowsScreen(undefined,[{alias:"example"},{alias:"reader"}]);
  await new Promise(resolve => setImmediate(resolve));
  get("host-input").value = "reader";
  events["host-input:input"]();
  for (let i=0;i<10;i++) events["tunnel-state-changed"]({payload:state});
  assert.equal(get("host-list").children.length, 2);
});

test("Windows keeps a port edit across tunnel events", async () => {
  const { events, state, get } = windowsScreen();
  await new Promise(resolve => setImmediate(resolve));
  const port = get("port-input");
  assert.equal(port.value, "9001");
  port.value = "8770";
  events["port-input:input"]?.();
  events["tunnel-state-changed"]({payload: state});
  assert.equal(port.value, "8770");
});

test("Windows refuses invalid ports instead of silently forwarding another port", async () => {
  const { events, calls, get } = windowsScreen();
  await new Promise(resolve => setImmediate(resolve));
  for (const value of ["", "0", "2e3", "1.5", "-1", "65536"]) {
    get("port-input").value = value;
    events["manual-form:submit"]({preventDefault() {}});
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(calls.length, 0, value);
  }
});

test("checking a different port never connects or saves it implicitly", async () => {
  const { events, calls, get } = windowsScreen();
  await new Promise(resolve => setImmediate(resolve));
  await events["btn-check:click"]();
  assert.equal(get("port-input").value, "9001");
  assert.equal(get("btn-apply").hidden, false);
  events["btn-apply:click"]();
  assert.equal(get("port-input").value, "8770");
  assert.deepEqual(calls.map(c => c.name), ["check_windows_server"]);
  events["manual-form:submit"]({preventDefault() {}});
  assert.equal(calls[1].args.remotePort, 8770);
  assert.equal(calls[1].name, "connect_host");
});

test("retry after a port edit connects with the displayed settings", async () => {
  const { events, calls, get } = windowsScreen();
  await new Promise(resolve => setImmediate(resolve));
  get("port-input").value = "9010";
  events["port-input:input"]();
  await events["btn-reconnect:click"]();
  assert.equal(calls[0].name, "connect_host");
  assert.equal(calls[0].args.remotePort, 9010);
});

test("a late diagnostic result cannot affect a different host", async () => {
  const { events, get } = windowsScreen();
  await new Promise(resolve => setImmediate(resolve));
  const pending = events["btn-check:click"]();
  get("host-input").value = "other";
  events["host-input:input"]();
  await pending;
  assert.equal(get("check-result").textContent, "");
  assert.equal(get("btn-apply").hidden, true);
  assert.equal(get("btn-check").disabled, false);
});

// Use the app's real markup and an idle tunnel. No server, credentials or WebView needed.
for (const hostname of ["localhost", "tauri.localhost"]) {
  test(`connection help and initial state on ${hostname}`, async () => {
    const foot = { textContent: html.match(/<footer class="foot">([\s\S]*?)<\/footer>/)[1] };
    const elements = new Map([...html.matchAll(/id="([^"]+)"/g)].map(([, id]) => [
      id, { value: "", dataset: {}, addEventListener() {}, classList: { toggle() {}, add() {} } },
    ]));
    const document = {
      body: { classList: { add() {} } },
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
