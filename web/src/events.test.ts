import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UNAUTHORIZED } from "./api";
import { EventsClient } from "./events";
import { ANSWER_MS } from "./live";

class FakeSocket {
  static made: FakeSocket[] = [];
  sent: string[] = [];
  readyState: 0 | 1 | 2 | 3 = 0;
  onopen: ((e: Event) => void) | null = null;
  onclose: ((e: CloseEvent) => void) | null = null;
  onmessage: ((e: MessageEvent) => void) | null = null;
  onerror: ((e: Event) => void) | null = null;
  constructor() {
    FakeSocket.made.push(this);
  }
  send(data: string) {
    this.sent.push(data);
  }
  close(code?: number) {
    this.readyState = 3;
    this.onclose?.({ code } as CloseEvent);
  }
  accept() {
    this.readyState = 1;
    this.onopen?.({} as Event);
  }
  receive(frame: unknown) {
    this.onmessage?.({ data: typeof frame === "string" ? frame : JSON.stringify(frame) } as MessageEvent);
  }
}

const latest = () => FakeSocket.made[FakeSocket.made.length - 1];

beforeEach(() => {
  FakeSocket.made = [];
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("EventsClient", () => {
  it("reconnects_with_backoff_and_resends_watch", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    client.watch("%1");
    expect(JSON.parse(latest().sent[0])).toEqual({ type: "watch", panes: ["%1"] });

    // Each failed attempt doubles the wait: 500, 1000, 2000, 4000, then 5000 at most.
    latest().close();
    expect(client.getState().connected).toBe(false);
    for (const wait of [500, 1000, 2000, 4000, 5000, 5000]) {
      const before = FakeSocket.made.length;
      vi.advanceTimersByTime(wait - 1);
      expect(FakeSocket.made.length).toBe(before);
      vi.advanceTimersByTime(1);
      expect(FakeSocket.made.length).toBe(before + 1);
      latest().close();
    }

    vi.advanceTimersByTime(5000);
    latest().accept();
    expect(client.getState().connected).toBe(true);
    expect(JSON.parse(latest().sent[0])).toEqual({ type: "watch", panes: ["%1"] });

    // A success starts the waits over.
    latest().close();
    const before = FakeSocket.made.length;
    vi.advanceTimersByTime(500);
    expect(FakeSocket.made.length).toBe(before + 1);
  });

  it("replaces_snapshot_on_tmux_frame", () => {
    const client = new EventsClient(() => new FakeSocket());
    const changed = vi.fn();
    client.subscribe(changed);
    client.start();
    latest().accept();
    latest().receive({ type: "tmux", snapshot: { sessions: [{ id: "$0", name: "a", activity: 1, windows: [] }] } });
    expect(client.getState().snapshot?.sessions[0].name).toBe("a");
    latest().receive({ type: "tmux", snapshot: { sessions: [] } });
    expect(client.getState().snapshot?.sessions).toEqual([]);
    expect(changed).toHaveBeenCalledTimes(3);
  });

  it("keeps old listings read-only until the replacement socket supplies its own snapshot", () => {
    const client = new EventsClient(() => new FakeSocket());
    const listener = vi.fn();
    client.onConversation("%1", listener);
    client.start();
    const old = latest();
    old.accept();
    const listing = { type: "tmux", snapshot: { sessions: [] } };
    expect(client.getState().snapshotSignal).toBeNull();
    old.receive(listing);
    const first = client.getState().snapshotSignal!;
    old.receive(listing);
    expect(client.getState().snapshotSignal).toBe(first);
    vi.setSystemTime(Date.now() + 60_000);
    client.wake();
    expect(first.aborted).toBe(true);
    expect(client.getState().snapshot).toEqual(listing.snapshot);
    old.accept();
    expect(client.getState().connected).toBe(false);
    latest().accept();
    old.receive(listing);
    old.receive({ type: "conversation", pane: "%1", items: [] });
    latest().receive({ type: "pong" });
    latest().receive({ type: "tmux", snapshot: {} });
    expect(listener).not.toHaveBeenCalled();
    expect(client.getState().snapshotSignal).toBeNull();
    latest().receive(listing);
    const fresh = client.getState().snapshotSignal!;
    expect(fresh).not.toBe(first);
    expect(fresh.aborted).toBe(false);
    client.stop();
    expect(fresh.aborted).toBe(true);
  });

  it("delivers conversation items to listeners of that pane only", () => {
    const client = new EventsClient(() => new FakeSocket());
    const mine = vi.fn();
    const other = vi.fn();
    client.onConversation("%1", mine);
    const undo = client.onConversation("%2", other);
    client.start();
    latest().accept();
    latest().receive({ type: "conversation", pane: "%1", items: [{ id: "a", kind: "assistant", text: "hi", ts: null }] });
    expect(mine).toHaveBeenCalledWith([{ id: "a", kind: "assistant", text: "hi", ts: null }], false);
    // The pane went on with another session: the listener is told to read again.
    latest().receive({ type: "conversation", pane: "%1", reset: true, items: [] });
    expect(mine).toHaveBeenLastCalledWith([], true);
    expect(other).not.toHaveBeenCalled();
    undo();
    latest().receive({ type: "conversation", pane: "%2", items: [] });
    expect(other).not.toHaveBeenCalled();
  });

  it("counts watchers so one leaving does not unwatch for the other", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    const first = client.watch("%1");
    const second = client.watch("%1");
    first();
    expect(JSON.parse(latest().sent[latest().sent.length - 1]).panes).toEqual(["%1"]);
    second();
    expect(JSON.parse(latest().sent[latest().sent.length - 1]).panes).toEqual([]);
  });

  it("ignores frames that are not JSON", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    expect(() => latest().receive("not json")).not.toThrow();
  });

  it("stops reconnecting after stop, and wake reconnects at once", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    latest().close();
    client.wake();
    expect(FakeSocket.made.length).toBe(2);
    latest().accept();
    client.stop();
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.made.length).toBe(2);
  });

  it("replaces a socket that has gone silent, and keeps one that is pinged", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    for (let n = 0; n < 6; n++) {
      vi.advanceTimersByTime(15_000);
      latest().receive({ type: "ping" });
    }
    expect(FakeSocket.made.length).toBe(1);
    vi.advanceTimersByTime(50_000);
    expect(FakeSocket.made.length).toBe(2);
    expect(FakeSocket.made[0].readyState).toBe(3);
    expect(client.getState().connected).toBe(false);
    client.stop();
  });

  it("wake replaces a socket that went silent while the page was asleep", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    client.wake();
    expect(FakeSocket.made.length).toBe(1);
    vi.setSystemTime(Date.now() + 60_000); // timers did not run while asleep
    client.wake();
    expect(FakeSocket.made.length).toBe(2);
    client.stop();
  });

  it("wake asks an open socket for an answer, and replaces it when none comes", () => {
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    client.wake();
    expect(latest().sent.map((text) => JSON.parse(text))).toEqual([{ type: "ping" }]);
    latest().receive({ type: "pong" });
    vi.advanceTimersByTime(ANSWER_MS);
    expect(FakeSocket.made.length).toBe(1);
    client.wake(); // the way to the server died while the page was hidden
    vi.advanceTimersByTime(ANSWER_MS);
    expect(FakeSocket.made.length).toBe(2);
    expect(FakeSocket.made[0].readyState).toBe(3);
    client.stop();
  });

  it("announces a sign-out the server closed the socket for, and stops", () => {
    const seen = vi.fn();
    window.addEventListener(UNAUTHORIZED, seen, { once: true });
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().accept();
    latest().close(4401);
    expect(seen).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.made.length).toBe(1);
  });

  it("asks whether the session is over when a connection is lost", async () => {
    const fetched = vi.fn(async () => new Response(JSON.stringify({ configured: true, authed: false })));
    vi.stubGlobal("fetch", fetched);
    const seen = vi.fn();
    window.addEventListener(UNAUTHORIZED, seen, { once: true });
    const client = new EventsClient(() => new FakeSocket());
    client.start();
    latest().close();
    await vi.advanceTimersByTimeAsync(0);
    expect(fetched).toHaveBeenCalledWith("/api/auth/state", expect.anything());
    expect(seen).toHaveBeenCalledTimes(1);
    client.stop();
  });
});
