// The live connection that carries tmux changes and new conversation items.

import { keyed, type Item, type ItemPatch, type Snapshot } from "./api";
import { announceSignedOut, askIfSignedOut, SIGNED_OUT, silenceWatch, type SilenceWatch } from "./live";

/** `again` says the pane went on with another session: what is shown is to be read anew. */
export type ConversationListener = (items: (Item | ItemPatch)[], again: boolean, sessionId?: string) => void;

type SocketLike = Pick<WebSocket, "send" | "close" | "readyState"> & {
  onopen: ((event: Event) => void) | null;
  onclose: ((event: CloseEvent) => void) | null;
  onmessage: ((event: MessageEvent) => void) | null;
  onerror: ((event: Event) => void) | null;
};

const FIRST_RETRY_MS = 500;
const LONGEST_RETRY_MS = 5000;

export interface EventsState {
  snapshot: Snapshot | null;
  connected: boolean;
  /** The last listing stays visible offline. Only a listing from this socket authorizes new writes. */
  snapshotSignal: AbortSignal | null;
}

export class EventsClient {
  private socket: SocketLike | null = null;
  private silence: SilenceWatch | null = null;
  private retry = FIRST_RETRY_MS;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private stopped = true;
  private state: EventsState = { snapshot: null, connected: false, snapshotSignal: null };
  private connection: AbortController | null = null;
  private listeners = new Set<() => void>();
  private watched = new Map<string, number>();
  private conversation = new Map<string, Set<ConversationListener>>();
  private programs = new Set<() => void>();

  constructor(private readonly open: () => SocketLike = defaultSocket) {}

  getState = (): EventsState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  start() {
    if (!this.stopped) return;
    this.stopped = false;
    this.connect();
  }

  stop() {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.drop();
  }

  /** Lets go of the socket without waiting for it to report that it closed. */
  private drop() {
    this.silence?.stop();
    this.silence = null;
    const socket = this.socket;
    this.socket = null;
    this.connection?.abort();
    this.connection = null;
    socket?.close();
    this.set({ connected: false, snapshotSignal: null });
  }

  /** Reconnects now instead of at the end of the current wait; an open socket is asked whether
   *  it still reaches the server. */
  wake() {
    if (this.stopped) return;
    if (this.socket && this.silence?.silent()) this.drop();
    if (this.state.connected) this.silence?.ask((text) => this.socket?.send(text));
    if (this.state.connected || this.socket) return;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.connect();
  }

  /** Asks for the conversation of a pane to be pushed. Returns the undo. */
  watch(pane: string): () => void {
    this.watched.set(pane, (this.watched.get(pane) ?? 0) + 1);
    this.sendWatch();
    return () => {
      const left = (this.watched.get(pane) ?? 1) - 1;
      if (left > 0) this.watched.set(pane, left);
      else this.watched.delete(pane);
      this.sendWatch();
    };
  }

  onConversation(pane: string, listener: ConversationListener): () => void {
    const set = this.conversation.get(pane) ?? new Set();
    set.add(listener);
    this.conversation.set(pane, set);
    return () => {
      set.delete(listener);
      if (!set.size) this.conversation.delete(pane);
    };
  }

  /** Told when something about the workspaces changed; what it is has to be asked for. */
  onPrograms(listener: () => void): () => void {
    this.programs.add(listener);
    return () => this.programs.delete(listener);
  }

  private set(change: Partial<EventsState>) {
    this.state = { ...this.state, ...change };
    for (const listener of this.listeners) listener();
  }

  private sendWatch() {
    if (this.socket && this.state.connected) {
      this.socket.send(JSON.stringify({ type: "watch", panes: [...this.watched.keys()] }));
    }
  }

  private connect() {
    const socket = this.open();
    this.socket = socket;
    const connection = new AbortController();
    this.connection = connection;
    // A phone that changed networks leaves a socket that never reports closing.
    const silence = silenceWatch(() => {
      if (this.socket !== socket) return;
      this.drop();
      this.connect();
    });
    this.silence = silence;
    socket.onopen = () => {
      if (this.socket !== socket) return;
      this.retry = FIRST_RETRY_MS;
      this.set({ connected: true });
      if (this.watched.size > 0) this.sendWatch();
    };
    socket.onmessage = (event) => {
      if (this.socket !== socket) return;
      silence.heard();
      let frame: { type?: string; snapshot?: Snapshot; pane?: string; session_id?: string; items?: (Item | ItemPatch)[]; reset?: boolean };
      try {
        frame = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (frame.type === "tmux" && Array.isArray(frame.snapshot?.sessions)) {
        this.set({ snapshot: frame.snapshot, snapshotSignal: connection.signal });
      } else if (frame.type === "conversation" && frame.pane && frame.items) {
        for (const listener of this.conversation.get(frame.pane) ?? []) {
          if (frame.session_id) listener(frame.items, frame.reset === true, frame.session_id);
          else listener(frame.items, frame.reset === true);
        }
      } else if (frame.type === "programs") {
        for (const listener of this.programs) listener();
      }
    };
    socket.onerror = () => socket.close();
    socket.onclose = (event) => {
      if (this.socket !== socket) return;
      this.drop();
      if (this.stopped) return;
      if (event.code === SIGNED_OUT) {
        this.stopped = true;
        announceSignedOut();
        return;
      }
      void askIfSignedOut();
      this.timer = setTimeout(() => {
        this.timer = null;
        this.connect();
      }, this.retry);
      this.retry = Math.min(this.retry * 2, LONGEST_RETRY_MS);
    };
  }
}

function defaultSocket(): SocketLike {
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  return new WebSocket(keyed(`${scheme}://${location.host}/ws/events`));
}
