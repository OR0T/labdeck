(() => {
  const tauri = window.__TAURI__;
  if (!tauri) return;
  const { invoke } = tauri.core;
  const { listen } = tauri.event;

  const isSettings = window.location.hash === "#settings";

  const el = {
    subtitle: document.getElementById("subtitle"),
    statusPill: document.getElementById("status-pill"),
    statusCard: document.getElementById("status-card"),
    statusTitle: document.getElementById("status-title"),
    statusMeta: document.getElementById("status-meta"),
    sunlightNotice: document.getElementById("sunlight-notice"),
    errorBox: document.getElementById("error-box"),
    btnReconnect: document.getElementById("btn-reconnect"),
    btnDisconnect: document.getElementById("btn-disconnect"),
    btnRefresh: document.getElementById("btn-refresh"),
    hostList: document.getElementById("host-list"),
    hostEmpty: document.getElementById("host-empty"),
    manualForm: document.getElementById("manual-form"),
    hostInput: document.getElementById("host-input"),
    portInput: document.getElementById("port-input"),
  };

  if (isSettings) {
    el.subtitle.textContent = "연결 상태 확인 및 SSH 서버 변경";
  }

  let currentState = null;
  let sshHosts = [];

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
      Boolean(t.last_error) ||
      Boolean(t.sunlight_notice);
    el.statusCard.classList.toggle("hidden", !showStatus);

    el.statusTitle.textContent =
      t.message ||
      (t.host ? `${t.host} (${STATUS_LABELS[t.status] || t.status})` : "연결된 서버가 없습니다.");

    const metaParts = [];
    if (t.host) metaParts.push(`ssh ${t.host}`);
    if (t.local_port) metaParts.push(`localhost:${t.local_port} → 127.0.0.1:${t.remote_port}`);
    el.statusMeta.textContent = metaParts.join(" · ");

    if (t.sunlight_notice) {
      el.sunlightNotice.textContent = t.sunlight_notice;
      el.sunlightNotice.classList.remove("hidden");
    } else {
      el.sunlightNotice.classList.add("hidden");
    }

    if (t.last_error) {
      el.errorBox.textContent = t.last_error;
      el.errorBox.classList.remove("hidden");
    } else {
      el.errorBox.classList.add("hidden");
    }

    const hasHost = Boolean(state.config.host);
    el.btnReconnect.disabled = !hasHost;
    el.btnDisconnect.disabled = t.status === "idle";

    if (state.config.host && !el.hostInput.value) {
      el.hostInput.value = state.config.host;
    }
    if (state.config.remote_port) {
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
    const activeHost = currentState?.config?.host || null;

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
      badge.textContent = activeHost === h.alias ? "선택됨" : "연결";

      btn.appendChild(main);
      btn.appendChild(badge);
      btn.addEventListener("click", () => connectTo(h.alias));
      el.hostList.appendChild(btn);
    }
  }

  async function connectTo(host) {
    const remotePort = Number.parseInt(el.portInput.value, 10) || 8770;
    try {
      const next = await invoke("connect_host", { host, remotePort });
      el.hostInput.value = host;
      renderState(next);
    } catch (err) {
      el.statusCard.classList.remove("hidden");
      el.errorBox.textContent = String(err);
      el.errorBox.classList.remove("hidden");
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

  el.manualForm.addEventListener("submit", (e) => {
    e.preventDefault();
    const host = el.hostInput.value.trim();
    if (!host) return;
    connectTo(host);
  });

  el.btnReconnect.addEventListener("click", () => invoke("reconnect"));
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
