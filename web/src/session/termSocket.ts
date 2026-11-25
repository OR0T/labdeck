// The connection that carries one pane's screen and keystrokes.

export type TermMode = "fit" | "native";

export interface TermHandlers {
  /** The server is about to resend the whole screen at this size. */
  onReset(cols: number, rows: number): void;
  onData(data: Uint8Array): void;
  /** The pane is gone for good; there will be no reconnect. */
  onClosed(): void;
  onConnection(up: boolean): void;
}

export interface TermSocket {
  send(data: Uint8Array): void;
  resize(cols: number, rows: number): void;
  close(): void;
}

const FIRST_RETRY_MS = 300;
const LONGEST_RETRY_MS = 3000;

/** `size` is asked at every (re)connect, so the first screen already has the right width. */
export function termSocket(pane: string, mode: TermMode, size: () => { cols: number; rows: number } | null, handlers: TermHandlers): TermSocket {
  let socket: WebSocket | null = null;
  let retry = FIRST_RETRY_MS;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let finished = false;

  function connect() {
    timer = null;
    const query = new URLSearchParams({ pane, mode });
    const wanted = mode === "fit" ? size() : null;
    if (wanted) {
      query.set("cols", String(wanted.cols));
      query.set("rows", String(wanted.rows));
    }
    const scheme = location.protocol === "https:" ? "wss" : "ws";
    const ws = new WebSocket(`${scheme}://${location.host}/ws/term?${query}`);
    ws.binaryType = "arraybuffer";
    socket = ws;
    ws.onopen = () => {
      retry = FIRST_RETRY_MS;
      handlers.onConnection(true);
    };
    ws.onmessage = (event) => {
      if (typeof event.data !== "string") {
        handlers.onData(new Uint8Array(event.data as ArrayBuffer));
        return;
      }
      const frame = JSON.parse(event.data);
      if (frame.type === "reset") handlers.onReset(frame.cols, frame.rows);
      else if (frame.type === "closed") {
        finished = true;
        handlers.onClosed();
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      socket = null;
      handlers.onConnection(false);
      if (finished) return;
      timer = setTimeout(connect, retry);
      retry = Math.min(retry * 2, LONGEST_RETRY_MS);
    };
  }

  // A phone drops the socket while the tab is in the background; come back at once.
  const wake = () => {
    if (document.visibilityState !== "visible" || finished || socket) return;
    if (timer) clearTimeout(timer);
    retry = FIRST_RETRY_MS;
    connect();
  };
  document.addEventListener("visibilitychange", wake);
  window.addEventListener("online", wake);
  connect();

  return {
    send(data) {
      if (socket?.readyState === WebSocket.OPEN) socket.send(data as Uint8Array<ArrayBuffer>);
    },
    resize(cols, rows) {
      if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: "resize", cols, rows }));
    },
    close() {
      finished = true;
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("online", wake);
      if (timer) clearTimeout(timer);
      const ws = socket;
      socket = null;
      ws?.close();
    },
  };
}
