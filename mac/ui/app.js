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
      "Windows OpenSSH를 사용합니다. 처음에는 PowerShell에서 SSH로 접속해 서버 키를 확인하세요. 앱은 비밀번호나 SSH 키를 저장하지 않습니다.";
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
    apply: document.getElementById("btn-apply"),
    result: document.getElementById("check-result"),
    connect: document.getElementById("btn-connect"),
  };

  if (isSettings) {
    el.subtitle.textContent = "연결 상태 확인 및 SSH 서버 변경";
  }

  let currentState = null;
  let sshHosts = [];
  let editing = false;
  let revision = 0;
  let confirmedPort = null;

  function edited() {
    editing = true;
    revision++;
    confirmedPort = null;
    el.result.textContent = "";
    el.apply.hidden = true;
  }

  function portNumber() {
    const raw = el.portInput.value;
    if (!/^\d{1,5}$/.test(raw) || Number(raw) < 1 || Number(raw) > 65535) {
      el.result.textContent = "서버 포트는 1부터 65535까지의 정수로 입력하세요.";
      el.portInput.focus();
      return null;
    }
    return Number(raw);
  }

  if (windows) {
    if (!isSettings) el.subtitle.textContent = "Linux 연구 서버의 터미널, 파일, GPU를 한 창에서 사용하세요.";
    document.getElementById("host-heading").textContent = "1. SSH 설정에서 호스트 선택";
    document.getElementById("destination-heading").textContent = "2. 선택한 호스트 확인 또는 직접 입력";
    document.getElementById("port-label").textContent = "서버 포트";
    document.getElementById("port-settings").open = true;
    el.manualForm.noValidate = true;
    el.hostInput.addEventListener("input", () => {
      edited();
      renderHosts();
    });
    el.portInput.addEventListener("input", edited);
    document.getElementById("btn-default").addEventListener("click", () => {
      edited();
      el.portInput.value = "8770";
      el.portInput.focus();
    });
    document.getElementById("btn-help").addEventListener("click", async () => {
      try { await invoke("show_windows_help"); }
      catch { el.result.textContent = "도움말 창을 열지 못했습니다. 도움말 메뉴에서 다시 시도하세요."; }
    });
    el.check.addEventListener("click", async () => {
      const host = el.hostInput.value.trim();
      if (!host) return askForHost();
      const remotePort = portNumber();
      if (remotePort === null || el.check.disabled) return;
      edited();
      const request = revision;
      el.check.disabled = true;
      el.result.textContent = "SSH로 내 계정의 labdeck 실행 상태를 확인하고 있습니다…";
      try {
        const port = await invoke("check_windows_server", { host, remotePort });
        if (request !== revision) return;
        confirmedPort = port;
        el.result.textContent = host + "에서 labdeck이 " + port + "번 포트로 실행 중입니다. " +
          (port === remotePort ? "연결을 누르세요." : "입력한 포트와 다릅니다.");
        el.apply.hidden = port === remotePort;
      } catch (err) {
        if (request === revision) el.result.textContent = String(err);
      } finally {
        el.check.disabled = false;
      }
    });
    el.apply.addEventListener("click", () => {
      if (confirmedPort === null) return;
      el.portInput.value = String(confirmedPort);
      el.apply.hidden = true;
      el.result.textContent = "확인한 포트 " + confirmedPort + "을 입력했습니다. 연결을 누르세요.";
      el.connect.focus();
    });
  }

  function askForHost() {
    el.result.textContent = "목록에서 호스트를 고르거나 SSH 별칭을 입력하세요.";
    el.hostInput.focus();
  }

  const STATUS_LABELS = {
    idle: "대기",
    connecting: "연결 중",
    connected: "연결됨",
    reconnecting: "재연결 중",
    error: "오류",
  };

  function renderState(state) {
    currentState = state;
    const t = state.tunnel;

    el.statusPill.textContent = STATUS_LABELS[t.status] || t.status;
    el.statusPill.className = `pill pill-${t.status}`;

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
    el.btnReconnect.disabled = !hasHost;
    el.btnDisconnect.disabled = t.status === "idle";

    if (!editing && state.config.host && (windows || !el.hostInput.value)) {
      el.hostInput.value = state.config.host;
    }
    if (!editing && state.config.remote_port) {
      el.portInput.value = String(state.config.remote_port);
    }

    renderHosts();
  }

  function formatHostDetail(h) {
    const parts = [];
    if (h.user && h.hostname) parts.push(`${h.user}@${h.hostname}`);
    else if (h.hostname) parts.push(h.hostname);
    else if (h.user) parts.push(h.user);
    if (h.port && h.port !== 22) parts.push(`:${h.port}`);
    if (h.proxy_jump) parts.push(`via ${h.proxy_jump}`);
    return parts.join(" ");
  }

  function renderHosts() {
    el.hostList.textContent = "";
    el.hostEmpty.classList.toggle("hidden", sshHosts.length > 0);
    const activeHost = windows ? el.hostInput.value : currentState?.config?.host;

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
      btn.addEventListener("click", () => {
        if (!windows) return connectTo(h.alias);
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
    if (remotePort === null || el.connect.disabled) return;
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
        if (request === revision) el.result.textContent = String(err);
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

  async function init() {
    await listen("tunnel-state-changed", (event) => {
      if (event.payload) renderState(event.payload);
    });
    const [state, hosts] = await Promise.all([invoke("get_state"), invoke("list_ssh_hosts")]);
    sshHosts = hosts;
    renderState(state);
  }

  init();
})();
