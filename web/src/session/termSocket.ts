// The connection that carries one pane's screen and keystrokes.

import { announceSignedOut, askIfSignedOut, SIGNED_OUT, silenceWatch, type SilenceWatch } from "../live";

export type TermMode = "fit" | "native" | "tile";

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
  let silence: SilenceWatch | null = null;

  /** Lets go of the socket without waiting for it to report that it closed. */
  function drop() {
    silence?.stop();
    silence = null;
    const ws = socket;
    socket = null;
    ws?.close();
    handlers.onConnection(false);
  }

  function connect() {
    timer = null;
    const query = new URLSearchParams({ pane, mode });
    const wanted = mode === "native" ? null : size();
    if (wanted) {
      query.set("cols", String(wanted.cols));
      query.set("rows", String(wanted.rows));
    }
    const scheme = location.protocol === "https:" ? "wss" : "ws";
    const ws = new WebSocket(`${scheme}://${location.host}/ws/term?${query}`);
    ws.binaryType = "arraybuffer";
    socket = ws;
    // A phone that changed networks leaves a socket that never reports closing.
    const quiet = silenceWatch(() => {
      if (socket !== ws) return;
      drop();
      connect();
    });
    silence = quiet;
    ws.onopen = () => {
      retry = FIRST_RETRY_MS;
      handlers.onConnection(true);
    };
    ws.onmessage = (event) => {
      quiet.heard();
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
    ws.onclose = (event) => {
      if (socket !== ws) return;
      drop();
      if (finished) return;
      if (event.code === SIGNED_OUT) {
        finished = true;
        announceSignedOut();
        return;
      }
      void askIfSignedOut();
      timer = setTimeout(connect, retry);
      retry = Math.min(retry * 2, LONGEST_RETRY_MS);
    };
  }

  // A phone drops the socket while the tab is in the background; come back at once.
  const wake = () => {
    if (document.visibilityState !== "visible" || finished) return;
    if (socket && silence?.silent()) drop();
    if (socket?.readyState === WebSocket.OPEN) silence?.ask((text) => socket?.send(text));
    if (socket) return;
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
      silence?.stop();
      silence = null;
      const ws = socket;
      socket = null;
      ws?.close();
    },
  };
}
