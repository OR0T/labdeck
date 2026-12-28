(() => {
  const tauri = window.__TAURI__;
  if (!tauri) return;
  const { invoke } = tauri.core;
  const { listen } = tauri.event;

  const isSettings = window.location.hash === "#settings";
  const windows = window.location.hostname === "tauri.localhost";
  if (windows) {
    document.body.classList.add("windows");
    document.querySelector(".foot").textContent =
      "Windows OpenSSH로 접속합니다. 앱은 SSH 비밀번호나 키를 저장하지 않습니다.";
  }

  const el = {
    subtitle: document.getElementById("subtitle"),
    statusPill: document.getElementById("status-pill"),
    statusCard: document.getElementById("status-card"),
    statusTitle: document.getElementById("status-title"),
    statusMeta: document.getElementById("status-meta"),
    errorBox: document.getElementById("error-box"),
    btnReconnect: document.getElementById("btn-reconnect"),
    btnDisconnect: document.getElementById("btn-disconnect"),
    btnRefresh: document.getElementById("btn-refresh"),
    hostList: document.getElementById("host-list"),
    hostEmpty: document.getElementById("host-empty"),
    manualForm: document.getElementById("manual-form"),
    hostInput: document.getElementById("host-input"),
    portInput: document.getElementById("port-input"),
    check: document.getElementById("btn-check"),
    setup: document.getElementById("btn-setup"),
    hint: document.getElementById("check-hint"),
    panel: document.getElementById("check-block"),
    reset: document.getElementById("btn-default"),
    apply: document.getElementById("btn-apply"),
    loginGuide: document.getElementById("btn-login-guide"),
    result: document.getElementById("check-result"),
    connect: document.getElementById("btn-connect"),
  };

  if (isSettings) {
    el.subtitle.textContent = "연결 상태 확인 및 SSH 서버 변경";
  }

  let currentState = null;
  let shownPort = null;
  let sshHosts = [];
  let editing = false;
  let revision = 0;
  let confirmedPort = null;
  let offer = null;
  let settingUp = false;
  let renderedHosts = null;
  let selectedAlias = null;
  const rows = new Map();

  function feedback(kind, text) {
    el.panel.dataset.state = kind;
    el.hint.hidden = !!text;
    el.result.textContent = text;
    el.loginGuide.hidden = kind !== "ready" || confirmedPort !== Number(el.portInput.value);
    if (currentState) renderPill(currentState.tunnel);
    const checkFirst = !kind || kind === "error";
    for (const [button, primary] of [[el.check, checkFirst], [el.connect, !checkFirst]]) {
      button.classList.toggle("btn-primary", primary);
      button.classList.toggle("btn-secondary", !primary);
    }
  }

  function edited() {
    editing = true;
    revision++;
    confirmedPort = null;
    offer = null;
    el.setup.hidden = true;
    el.connect.hidden = false;
    feedback("", "");
    el.apply.hidden = true;
  }

  function portNumber() {
    const raw = el.portInput.value;
    if (!/^\d{1,5}$/.test(raw) || Number(raw) < 1 || Number(raw) > 65535) {
      feedback("error", "서버 포트는 1부터 65535까지의 정수로 입력하세요.");
      el.portInput.focus();
      return null;
    }
    return Number(raw);
  }

  if (windows) {
    if (!isSettings) el.subtitle.textContent = "SSH로 Linux 서버에 연결합니다.";
    document.getElementById("host-heading").textContent = "저장된 SSH 호스트";
    el.hostEmpty.textContent = "저장된 별칭이 없습니다. 아래 SSH 호스트에 사용자@서버를 직접 입력하세요.";
    el.hostInput.placeholder = "예: my-lab 또는 user@server";
    document.getElementById("destination-heading").textContent = "서버 연결";
    document.getElementById("port-label").textContent = "서버 포트 (labdeck)";
    document.getElementById("port-settings").open = true;
    el.portInput.setAttribute("aria-describedby", "port-note");
    el.manualForm.noValidate = true;
    el.hostInput.addEventListener("input", () => {
      edited();
      renderHosts();
    });
    el.portInput.addEventListener("input", edited);
    el.reset.addEventListener("click", () => {
      edited();
      el.portInput.value = "8770";
      el.portInput.focus();
    });
    document.getElementById("btn-help").addEventListener("click", async () => {
      const error = document.getElementById("help-error");
      error.textContent = "";
      try { await invoke("show_windows_help"); }
      catch { error.textContent = "도움말 창을 열지 못했습니다. 도움말 메뉴에서 다시 시도하세요."; }
    });
    el.check.addEventListener("click", () => checkServer("check"));
    // Implicit submit normally clicks Connect, even when Check is primary.
    // Only an explicit click on a setup or port offer should accept it.
    el.manualForm.addEventListener("keydown", event => {
      if (event.key !== "Enter" || event.isComposing ||
        (event.target !== el.hostInput && event.target !== el.portInput)) return;
      if (event.repeat) return event.preventDefault();
      if (confirmedPort !== null && confirmedPort === Number(el.portInput.value)) return;
      event.preventDefault();
      if (offer || confirmedPort !== null) return el.panel.focus();
      return checkServer("check");
    });
    el.setup.addEventListener("click", () => offer && checkServer(offer.action));
    el.apply.addEventListener("click", () => {
      if (confirmedPort === null) return;
      el.portInput.value = String(confirmedPort);
      el.apply.hidden = true;
      el.connect.hidden = false;
      feedback("ready", confirmedPort + "번 포트로 연결할 수 있습니다.");
      el.connect.focus();
    });
  }

  function lockSetup(locked) {
    settingUp = locked;
    for (const input of [el.hostInput, el.portInput, el.reset, el.btnRefresh, el.setup]) {
      input.disabled = locked;
    }
    el.btnReconnect.disabled = locked || !currentState?.config?.host;
    for (const row of rows.values()) row.btn.disabled = locked;
  }

  async function checkServer(operation) {
    if (el.check.disabled || el.connect.disabled) return;
    const host = el.hostInput.value.trim();
    if (!host) return askForHost();
    const remotePort = portNumber();
    if (remotePort === null) return;
    const changing = operation !== "check";
    const trigger = changing ? el.setup : el.check;
    const hadFocus = document.activeElement === trigger;
    if (changing && (offer?.host !== host || offer.remotePort !== remotePort || offer.action !== operation)) {
      edited();
      return feedback("error", "접속 정보가 바뀌었습니다. 서버를 다시 확인하세요.");
    }
    edited();
    const request = revision;
    el.check.disabled = el.connect.disabled = true;
    if (changing) lockSetup(true);
    feedback("busy", operation === "install" ? "공식 파일을 받아 검증한 뒤 서버를 시작합니다. 최대 2분 정도 걸립니다." :
      changing ? "기존 서버를 시작하고 있습니다…" : "SSH로 내 계정의 서버를 확인하고 있습니다…");
    try {
      const reply = await invoke("check_windows_server", {host, remotePort, operation});
      if (request !== revision) return;
      if (reply.state === "available" && !changing && ["install","start"].includes(reply.action)) {
        const install = reply.action === "install";
        offer = {host, remotePort, action:reply.action};
        feedback("offer", host + " · " + reply.account + " 계정 · " + remotePort + "번 포트\n" +
          (install ? "이 계정에 labdeck이 없습니다. ‘설치하고 실행’을 누르면 공식 Linux 실행 파일을 ~/.local/bin에 설치하고 시작합니다." :
            "labdeck이 설치되어 있지만 꺼져 있습니다. ‘서버 실행’을 누르면 기존 프로그램을 시작합니다.") +
          " 앱을 닫아도 서버는 계속 실행됩니다.");
        el.setup.textContent = install ? "설치하고 실행" : "서버 실행";
        el.setup.hidden = false;
        el.connect.hidden = true;
        return;
      }
      const port = reply.port;
      if (reply.state !== "running" || !Number.isInteger(port) || port < 1 || port > 65535)
        throw new Error("서버 상태를 확인할 수 없습니다. 다시 확인하세요.");
      confirmedPort = port;
      feedback("ready", host + "에서 내 계정의 labdeck이 " + port + "번 포트로 실행 중입니다. " +
        (port === remotePort ? "‘연결’을 누르세요." :
          "입력한 " + remotePort + "번과 다릅니다. ‘확인한 포트 적용’을 누른 뒤 연결하세요."));
      el.apply.hidden = port === remotePort;
      el.connect.hidden = port !== remotePort;
    } catch (err) {
      if (request === revision) feedback("error", String(err));
    } finally {
      if (changing) lockSetup(false);
      el.check.disabled = el.connect.disabled = false;
      // New actions appear before the disabled trigger. Tab to them from the
      // result, unless the user moved elsewhere while waiting for SSH.
      if (hadFocus && request === revision && [trigger, document.body].includes(document.activeElement)) {
        el.panel.focus();
      }
    }
  }

  function askForHost() {
    feedback("error", "목록에서 호스트를 고르거나 SSH 별칭 또는 사용자@서버를 입력하세요.");
    el.hostInput.focus();
  }

  const STATUS_LABELS = {
    idle: "대기",
    connecting: "연결 중",
    connected: "연결됨",
    reconnecting: "재연결 중",
    error: "오류",
  };

  function renderPill(t) {
    if (windows && !isSettings && t.status === "idle" && !t.last_error && el.panel.dataset.state === "ready") {
      const applied = confirmedPort === Number(el.portInput.value);
      el.statusPill.textContent = applied ? "연결 준비됨" : "포트 확인";
      el.statusPill.className = applied ? "pill pill-ready" : "pill pill-idle";
      return;
    }
    el.statusPill.textContent = STATUS_LABELS[t.status] || t.status;
    el.statusPill.className = `pill pill-${t.status}`;
  }

  function renderState(state) {
    currentState = state;
    const t = state.tunnel;
    renderPill(t);

    const showStatus =
      isSettings ||
      t.status !== "idle" ||
      Boolean(t.last_error);
    el.statusCard.classList.toggle("hidden", !showStatus);

    el.statusTitle.textContent =
      t.message ||
      (t.host ? `${t.host} (${STATUS_LABELS[t.status] || t.status})` : "연결된 서버가 없습니다.");

    const metaParts = [];
    if (t.host) metaParts.push(`ssh ${t.host}`);
    if (windows && t.host) {
      if (t.local_port) metaParts.push(`이 PC ${t.local_port}${t.port_fallback ? " (대체 포트)" : ""}`);
      metaParts.push(`서버 ${t.remote_port}`);
    } else if (t.local_port) metaParts.push(`localhost:${t.local_port} → 127.0.0.1:${t.remote_port}`);
    el.statusMeta.textContent = metaParts.join(" · ");

    if (t.last_error) {
      el.errorBox.textContent = t.last_error;
      el.errorBox.classList.remove("hidden");
    } else {
      el.errorBox.classList.add("hidden");
    }

    const hasHost = Boolean(state.config.host);
    el.btnReconnect.disabled = settingUp || !hasHost;
    el.btnDisconnect.disabled = t.status === "idle";

    if (!editing && state.config.host && (windows || !el.hostInput.value)) {
      el.hostInput.value = state.config.host;
    }
    // Only a port that is new here: this runs at every try to connect, while another may be typed.
    if (!editing && state.config.remote_port && state.config.remote_port !== shownPort) {
      shownPort = state.config.remote_port;
      el.portInput.value = String(state.config.remote_port);
    }

    renderHosts();
  }

  function formatHostDetail(h) {
    const parts = [];
    if (h.user && h.hostname) parts.push(`${h.user}@${h.hostname}`);
    else if (h.hostname) parts.push(h.hostname);
    else if (h.user) parts.push(h.user);
    if (h.port && h.port !== 22) parts.push(windows ? `SSH 포트 ${h.port}` : `:${h.port}`);
    if (h.proxy_jump) parts.push(`via ${h.proxy_jump}`);
    return parts.join(windows ? " · " : " ");
  }

  function renderHosts() {
    const activeHost = windows ? el.hostInput.value.trim() : currentState?.config?.host;
    if (windows && renderedHosts === sshHosts) {
      if (activeHost !== selectedAlias) {
        for (const alias of [selectedAlias, activeHost]) {
          const row = rows.get(alias);
          if (!row) continue;
          const selected = alias === activeHost;
          row.btn.classList.toggle("active", selected);
          row.btn.setAttribute("aria-pressed", String(selected));
          row.badge.textContent = selected ? "선택됨" : "선택";
        }
        selectedAlias = activeHost;
      }
      return;
    }
    renderedHosts = sshHosts;
    selectedAlias = activeHost;
    rows.clear();
    el.hostList.textContent = "";
    el.hostEmpty.classList.toggle("hidden", sshHosts.length > 0);

    for (const h of sshHosts) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `host-item${activeHost === h.alias ? " active" : ""}`;

      const main = document.createElement("div");
      main.className = "host-main";

      const alias = document.createElement("div");
      alias.className = "host-alias";
      alias.textContent = h.alias;
      main.appendChild(alias);

      const detailText = formatHostDetail(h);
      if (detailText) {
        const detail = document.createElement("div");
        detail.className = "host-detail";
        detail.textContent = detailText;
        main.appendChild(detail);
      }

      const badge = document.createElement("span");
      badge.className = "host-badge";
      badge.textContent = activeHost === h.alias ? "선택됨" : windows ? "선택" : "연결";

      btn.appendChild(main);
      btn.appendChild(badge);
      if (windows) {
        rows.set(h.alias, {btn, badge});
        btn.setAttribute("aria-pressed", String(activeHost === h.alias));
        btn.disabled = settingUp;
      }
      btn.addEventListener("click", () => {
        if (!windows) return connectTo(h.alias);
        if (settingUp) return;
        edited();
        el.hostInput.value = h.alias;
        renderHosts();
        el.hostInput.focus();
      });
      el.hostList.appendChild(btn);
    }
  }

  async function connectTo(host) {
    const remotePort = windows ? portNumber() : Number.parseInt(el.portInput.value, 10) || 8770;
    if (remotePort === null || el.connect.disabled || el.connect.hidden) return;
    if (windows) {
      edited();
      el.connect.disabled = true;
    }
    const request = revision;
    try {
      const next = await invoke("connect_host", { host, remotePort });
      if (request !== revision) return;
      editing = false;
      el.hostInput.value = host;
      renderState(next);
    } catch (err) {
      if (windows) {
        if (request === revision) feedback("error", String(err));
        return;
      }
      el.statusCard.classList.remove("hidden");
      el.errorBox.textContent = String(err);
      el.errorBox.classList.remove("hidden");
    } finally {
      if (windows) el.connect.disabled = false;
    }
  }

  async function refreshHosts() {
    try {
      sshHosts = await invoke("list_ssh_hosts");
      renderHosts();
    } catch {
      sshHosts = [];
      renderHosts();
    }
  }

  function connectFromForm() {
    const host = el.hostInput.value.trim();
    if (!host) return windows ? askForHost() : undefined;
    return connectTo(host);
  }

  el.manualForm.addEventListener("submit", (e) => {
    e.preventDefault();
    return connectFromForm();
  });

  el.btnReconnect.addEventListener("click", () =>
    windows && editing ? connectFromForm() : invoke("reconnect"));
  el.btnDisconnect.addEventListener("click", () => invoke("disconnect"));
  el.btnRefresh.addEventListener("click", () => refreshHosts());

  // A local walkthrough, separate from the form, server offers and tunnel events.
  function setupConnectionGuide(state) {
    const byId = id => document.getElementById(id);
    const guide = byId("connection-guide");
    const replay = byId("btn-guide");
    const back = byId("guide-back");
    const next = byId("guide-next");
    const skip = byId("guide-skip");
    const steps = ["host", "server", "login"];
    const last = steps.length - 1;
    let current = 0;
    let opener = null;

    function show(index, focus = true) {
      current = index;
      guide.hidden = false;
      replay.hidden = true;
      guide.dataset.step = steps[index];
      steps.forEach((name, i) => {
        byId("guide-" + name).hidden = i !== index;
        byId("step-" + name).setAttribute("aria-current", i === index ? "step" : "false");
      });
      back.hidden = index === 0;
      skip.hidden = index === last;
      next.textContent = index === last ? "안내 마치기" : "다음 안내";
      if (focus) byId("guide-" + steps[index]).querySelector("h2").focus();
    }

    function close() {
      guide.hidden = true;
      replay.hidden = false;
      const target = opener || el.hostList.firstElementChild || el.hostInput;
      (target.hidden || target.disabled ? replay : target).focus();
    }

    replay.addEventListener("click", () => { opener = replay; show(0); });
    el.loginGuide.addEventListener("click", () => { opener = el.loginGuide; show(last); });
    back.addEventListener("click", () => show(current - 1));
    next.addEventListener("click", () => current === last ? close() : show(current + 1));
    skip.addEventListener("click", close);
    document.addEventListener("keydown", event => {
      if (guide.hidden || event.key !== "Escape" || event.isComposing || event.defaultPrevented) return;
      if (event.target !== document.body && !guide.contains(event.target)) return;
      event.preventDefault();
      close();
    });

    // Mark the first display, even if the user goes straight to the form or reloads.
    // With storage blocked, leave the guide available on demand without nagging.
    if (isSettings || editing || state.config.host || state.tunnel.status !== "idle" || state.tunnel.last_error) return;
    const key = "labdeck.windows.connectionGuide.v1";
    for (const store of ["localStorage", "sessionStorage"]) {
      try {
        if (window[store].getItem(key)) return;
        window[store].setItem(key, "seen");
      } catch {
        continue;
      }
      show(0, false);
      break;
    }
  }

  async function init() {
    await listen("tunnel-state-changed", (event) => {
      if (event.payload) renderState(event.payload);
    });
    const [state, hosts] = await Promise.all([invoke("get_state"), invoke("list_ssh_hosts")]);
    sshHosts = hosts;
    renderState(state);
    if (windows) {
      if (!state.config.host && !editing) feedback("", "");
      setupConnectionGuide(state);
    }
  }

  init();
})();
