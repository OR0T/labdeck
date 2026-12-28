import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../ui/app.js", import.meta.url), "utf8");
const html = readFileSync(new URL("../ui/index.html", import.meta.url), "utf8");

function storage() {
  const data = new Map();
  return { data, getItem: key => data.get(key), setItem: (key, value) => data.set(key, value) };
}

function connectionScreen({
  check = async () => ({state:"running", port:8770}), hosts = [],
  showHelp = async () => {},
  config = { host: "example", remote_port: 9001 }, tunnel = { status: "idle" },
  hostname = "tauri.localhost", hash = "", localStorage = storage(), sessionStorage,
} = {}) {
  const events = {}, calls = [];
  const foot = { textContent: html.match(/<footer class="foot">([\s\S]*?)<\/footer>/)[1] };
  function element(id, tag = "") {
    const classes = new Set(tag.match(/class="([^"]*)"/)?.[1].split(" "));
    const listeners = {};
    return {
      id, value: "", dataset: {}, attributes: {}, children: [], hidden: /\shidden\b/.test(tag),
      classList: { add() {}, remove() {}, toggle(name, on) { on ? classes.add(name) : classes.delete(name); },
        contains: name => classes.has(name) },
      focus() { document.activeElement = this; },
      appendChild(child) { this.children.push(child); },
      get firstElementChild() { return this.children[0]; },
      setAttribute(name, value) { this.attributes[name] = value; },
      querySelector(selector) { assert.equal(selector, "h2"); return this.heading ??= element(id + "-heading"); },
      contains(node) { return id === "connection-guide" && node.id.startsWith("guide-"); },
      addEventListener(type, fn) { listeners[type] = fn; if (id) events[id + ":" + type] = fn; },
      click() { return listeners.click(); },
    };
  }
  const elements = new Map([...html.matchAll(/<[^<>]*\bid="([^"]+)"[^<>]*>/g)]
    .map(([tag, id]) => [id, element(id, tag)]));
  const state = { config, tunnel };
  const document = {
    createElement: () => element(),
    addEventListener(type, fn) { events[type] = fn; },
    body: { classList: { add() {} } },
    querySelector: selector => selector === ".foot" ? foot : null, getElementById: id => elements.get(id),
  };
  const window = {
    location: { hostname, hash }, localStorage, sessionStorage,
    __TAURI__: {
      event: { listen: async (name, fn) => { events[name] = fn; } },
      core: { invoke: async (name, args) => {
        if (name === "list_ssh_hosts") return hosts;
        if (name !== "get_state") calls.push({ name, args });
        if (name === "check_windows_server") return check(args);
        if (name === "show_windows_help") return showHelp();
        return state;
      } },
    },
  };
  runInNewContext(source, { document, window });
  return { events, calls, state, get: id => elements.get(id), document, foot, localStorage };
}

for (const [action, label] of [["install", "설치하고 실행"], ["start", "서버 실행"]]) {
  test("Windows requires an explicit " + action + " on the checked account", async () => {
    const { events, calls, get } = connectionScreen({ check: async ({operation}) =>
      operation === "check" ? {state:"available",action,account:"researcher"} : {state:"running",port:9001} });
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

test("Enter in a Windows field checks first and never accepts an install or changed port", async () => {
  for (const reply of [{state:"available", action:"install", account:"owner"}, {state:"running", port:8770}]) {
    const { calls, events, get } = connectionScreen({ check: async () => reply });
    await new Promise(resolve => setImmediate(resolve));
    let prevented = 0;
    const enter = {key:"Enter", target:get("host-input"), preventDefault() { prevented++; }};
    const press = events["manual-form:keydown"];
    await press({...enter, isComposing:true});
    await press({...enter, target:get("btn-connect")});
    assert.equal(prevented, 0);
    await press(enter);
    await press({...enter, target:get("port-input")});
    assert.equal(prevented, 2);
    assert.deepEqual(calls.map(c => c.args.operation), ["check"]);
    assert.equal(get("btn-connect").hidden, true);
    if (reply.port) {
      get("btn-apply").click();
      await press(enter);
      assert.equal(prevented, 2, "the checked port now uses the normal form submit");
      await press({...enter, repeat:true});
      assert.equal(prevented, 3, "holding Enter through a response must not connect");
      get("host-input").value = "changed";
      events["host-input:input"]();
      await press(enter);
      assert.equal(prevented, 4);
      assert.equal(calls[1].args.host, "changed");
    }
  }
});

test("guide replay and a failed help window leave the checked account and offer intact", async () => {
  const { get, calls, document } = connectionScreen({
    check: async () => ({state:"available", action:"install", account:"reader"}),
    showHelp: async () => { throw new Error("unavailable"); },
  });
  await new Promise(resolve => setImmediate(resolve));
  get("btn-check").focus();
  await get("btn-check").click();
  assert.equal(document.activeElement, get("check-block"));
  get("btn-guide").click();
  get("guide-next").click();
  get("guide-skip").click();
  await get("btn-help").click();
  assert.match(get("help-error").textContent, /도움말/);
  assert.match(get("check-result").textContent, /reader.*9001/);
  assert.equal(get("btn-setup").hidden, false);
  assert.deepEqual(calls.map(c => c.name), ["check_windows_server", "show_windows_help"]);
});

test("a check finishing during a walkthrough never takes its focus", async () => {
  const { get, document } = connectionScreen();
  await new Promise(resolve => setImmediate(resolve));
  get("btn-check").focus();
  const pending = get("btn-check").click();
  get("btn-guide").click();
  await pending;
  assert.equal(document.activeElement, get("guide-host").heading);
  assert.equal(get("btn-apply").hidden, false);
});

test("editing a host or port invalidates an installation offer", async () => {
  const {events,calls,get} = connectionScreen({ check: async () => ({state:"available",action:"install",account:"reader"}) });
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
  const {events,calls,get} = connectionScreen({ check: async ({operation}) => {
    if (operation === "check") return {state:"available",action:"install",account:"reader"};
    throw "체크섬 오류";
  } });
  await new Promise(resolve => setImmediate(resolve));
  await events["btn-check:click"]();
  await events["btn-setup:click"]();
  assert.match(get("check-result").textContent, /체크섬 오류/);
  assert.equal(get("btn-check").disabled, false);
  assert.equal(get("btn-setup").hidden, true);
  assert.equal(calls.length, 2);
});

test("tunnel status changes and typing do not replace the SSH host buttons", async () => {
  const {events, state, get} = connectionScreen({ hosts: [{alias:"example"},{alias:"reader"}] });
  await new Promise(resolve => setImmediate(resolve));
  get("host-input").value = "reader";
  events["host-input:input"]();
  for (let i=0;i<10;i++) events["tunnel-state-changed"]({payload:state});
  assert.equal(get("host-list").children.length, 2);
});

test("Windows keeps a port edit across tunnel events", async () => {
  const { events, state, get } = connectionScreen();
  await new Promise(resolve => setImmediate(resolve));
  const port = get("port-input");
  assert.equal(port.value, "9001");
  port.value = "8770";
  events["port-input:input"]?.();
  events["tunnel-state-changed"]({payload: state});
  assert.equal(port.value, "8770");
});

test("Windows refuses invalid ports instead of silently forwarding another port", async () => {
  const { events, calls, get } = connectionScreen();
  await new Promise(resolve => setImmediate(resolve));
  for (const value of ["", "0", "2e3", "1.5", "-1", "65536"]) {
    get("port-input").value = value;
    events["manual-form:submit"]({preventDefault() {}});
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(calls.length, 0, value);
  }
});

test("checking a different port never connects or saves it implicitly", async () => {
  const { events, calls, get } = connectionScreen();
  await new Promise(resolve => setImmediate(resolve));
  await events["btn-check:click"]();
  assert.equal(get("port-input").value, "9001");
  assert.match(get("check-result").textContent, /8770.*9001.*확인한 포트 적용/);
  assert.equal(get("status-pill").textContent, "포트 확인");
  assert.equal(get("btn-login-guide").hidden, true);
  assert.equal(get("btn-apply").hidden, false);
  events["btn-apply:click"]();
  assert.equal(get("port-input").value, "8770");
  assert.equal(get("status-pill").textContent, "연결 준비됨");
  assert.equal(get("btn-login-guide").hidden, false);
  assert.equal(get("btn-connect").classList.contains("btn-primary"), true);
  assert.deepEqual(calls.map(c => c.name), ["check_windows_server"]);
  events["manual-form:submit"]({preventDefault() {}});
  assert.equal(calls[1].args.remotePort, 8770);
  assert.equal(calls[1].name, "connect_host");
});

test("a successful check never claims a connection, survives idle refresh and resets on edit", async () => {
  const { state, events, get } = connectionScreen({check: async () => ({state:"running",port:9001})});
  await new Promise(resolve => setImmediate(resolve));
  await events["btn-check:click"]();
  const pill = get("status-pill");
  assert.equal(pill.textContent, "연결 준비됨");
  events["tunnel-state-changed"]({payload:state});
  assert.equal(pill.textContent, "연결 준비됨");
  events["host-input:input"]();
  assert.equal(pill.textContent, "대기");
  events["tunnel-state-changed"]({payload:{...state, tunnel:{status:"connected"}}});
  assert.equal(pill.textContent, "연결됨");
});

test("retry after a port edit connects with the displayed settings", async () => {
  const { events, calls, get } = connectionScreen();
  await new Promise(resolve => setImmediate(resolve));
  get("port-input").value = "9010";
  events["port-input:input"]();
  await events["btn-reconnect:click"]();
  assert.equal(calls[0].name, "connect_host");
  assert.equal(calls[0].args.remotePort, 9010);
});

test("a late diagnostic result cannot affect a different host", async () => {
  const { events, get } = connectionScreen();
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
async function firstLaunch(options = {}) {
  const screen = connectionScreen({ config: { remote_port: 8770 }, ...options });
  await new Promise(resolve => setImmediate(resolve));
  return screen;
}

for (const hostname of ["localhost", "tauri.localhost"]) {
  test(`connection help and initial state on ${hostname}`, async () => {
    const { get, foot, events, localStorage } = await firstLaunch({ hostname });
    const windows = hostname === "tauri.localhost";
    assert.equal(get("port-input").value, "8770");
    assert.equal(get("btn-disconnect").disabled, true);
    assert.match(foot.textContent, windows ? /Windows OpenSSH/ : /키체인/);
    assert.equal(get("connection-guide").hidden, !windows);
    assert.equal(Boolean(events["btn-guide:click"]), windows);
    assert.equal(localStorage.data.size, windows ? 1 : 0);
  });
}

test("Mac host buttons still connect directly and leave the walkthrough uninitialized", async () => {
  const { get, calls, events } = await firstLaunch({ hostname:"localhost", hosts:[{alias:"lab", port:2222}] });
  await get("host-list").firstElementChild.click();
  assert.deepEqual(calls.map(c => c.name), ["connect_host"]);
  assert.equal(calls[0].args.host, "lab");
  assert.equal(calls[0].args.remotePort, 8770);
  assert.equal(events["guide-next:click"], undefined);
});

test("the three steps, skip and replay are local and never fill in the example", async () => {
  const { get, calls, events, state, document, localStorage } = await firstLaunch();
  const guide = get("connection-guide");
  function at(step) {
    assert.equal(guide.hidden, false);
    assert.equal(guide.dataset.step, step);
    for (const name of ["host", "server", "login"]) {
      assert.equal(get("guide-" + name).hidden, step !== name);
      assert.equal(get("step-" + name).attributes["aria-current"], step === name ? "step" : "false");
    }
  }
  at("host");
  assert.equal(get("btn-check").classList.contains("btn-primary"), true);
  assert.equal(get("guide-next").textContent, "다음 안내");
  assert.equal(get("guide-back").hidden, true);
  get("guide-next").click();
  at("server");
  assert.equal(document.activeElement, get("guide-server").heading);
  get("guide-back").click();
  at("host");
  get("guide-next").click();
  get("guide-next").click();
  at("login");
  get("guide-next").click();
  assert.equal(document.activeElement, get("host-input"));
  events["tunnel-state-changed"]({payload:state});
  assert.equal(guide.hidden, true);
  get("btn-guide").click();
  at("host");
  get("guide-skip").click();
  assert.equal(document.activeElement, get("btn-guide"));
  assert.equal(get("host-input").value, "");
  assert.equal(get("port-input").value, "8770");
  assert.deepEqual(calls, []);
  const reopened = await firstLaunch({ localStorage });
  assert.equal(reopened.get("connection-guide").hidden, true);
  assert.equal(reopened.get("btn-guide").hidden, false);
});

test("returning, settings, busy and error windows never auto-open or consume the first visit", async () => {
  for (const options of [
    { config: { host:"lab", remote_port:9123 } }, { hash:"#settings" },
    { tunnel:{status:"reconnecting"} }, { tunnel:{status:"idle",last_error:"failed"} },
  ]) {
    const { get, localStorage, calls } = await firstLaunch(options);
    assert.equal(get("connection-guide").hidden, true);
    assert.equal(localStorage.data.size, 0);
    get("btn-guide").click();
    assert.equal(get("connection-guide").hidden, false);
    assert.deepEqual(calls, []);
  }
});

test("storage failure allows session-only display or manual replay without blocking help", async () => {
  const blocked = { getItem() { throw new Error("blocked"); } };
  const sessionStorage = storage();
  const options = { localStorage: blocked, sessionStorage };
  assert.equal((await firstLaunch(options)).get("connection-guide").hidden, false);
  assert.equal((await firstLaunch(options)).get("connection-guide").hidden, true);
  const { get, calls } = await firstLaunch({localStorage: blocked, sessionStorage: blocked});
  assert.equal(get("connection-guide").hidden, true);
  get("btn-guide").click();
  assert.equal(get("connection-guide").hidden, false);
  await get("btn-help").click();
  assert.deepEqual(calls.map(c => c.name), ["show_windows_help"]);
});

test("Escape respects Korean composition and focus in the actual form", async () => {
  const { get, events, calls } = await firstLaunch();
  const escape = { key:"Escape", target:get("guide-next") };
  events.keydown({ ...escape, isComposing:true });
  events.keydown({ ...escape, target:get("host-input") });
  assert.equal(get("connection-guide").hidden, false);
  events.keydown({ ...escape, preventDefault() {} });
  assert.equal(get("connection-guide").hidden, true);
  assert.deepEqual(calls, []);
});

test("SSH selection and login guidance preserve the actual port and require explicit connection", async () => {
  const { get, calls, document } = await firstLaunch({
    hosts: [{alias:"my-lab", hostname:"lab.example", port:2222}],
    check: async () => ({state:"running", port:9012}),
  });
  get("guide-skip").click();
  const host = get("host-list").firstElementChild;
  assert.equal(document.activeElement, host);
  assert.match(host.firstElementChild.children[1].textContent, /SSH 포트 2222/);
  host.click();
  assert.equal(get("host-input").value, "my-lab");
  assert.equal(get("port-input").value, "8770");
  assert.deepEqual(calls, []);
  await get("btn-check").click();
  get("btn-apply").click();
  get("btn-login-guide").click();
  assert.equal(get("connection-guide").dataset.step, "login");
  get("guide-next").click();
  assert.equal(document.activeElement, get("btn-login-guide"));
  assert.equal(get("port-input").value, "9012");
  assert.deepEqual(calls.map(c => c.args.operation), ["check"]);
});

test("guide markup uses local, non-submit controls and the actual Linux setup command", () => {
  const guide = html.match(/<section [^>]*id="connection-guide"[^>]*>([\s\S]*?)<\/section>/)[1];
  assert.doesNotMatch(guide, /<(?:form|input|a)\b|onclick=|src=/);
  for (const [button] of guide.matchAll(/<button[^>]*>/g)) assert.match(button, /type="button"/);
  assert.equal([...guide.matchAll(/<h2 tabindex="-1"/g)].length, 3);
  assert.match(guide, /ssh my-lab[\s\S]*확인한 포트 적용[\s\S]*~\/\.local\/bin\/labdeck setup-code/);
});
