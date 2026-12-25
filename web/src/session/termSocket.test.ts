import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { termSocket, type TermHandlers } from "./termSocket";

class Socket {
  static OPEN = 1;
  static all: Socket[] = [];
  readyState = 0;
  sent: unknown[] = [];
  binaryType = "";
  onopen?: () => void;
  onmessage?: (event: { data: unknown }) => void;
  onclose?: (event: { code: number }) => void;
  constructor(readonly url: string) {
    Socket.all.push(this);
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  send(data: unknown) {
    this.sent.push(data);
  }
  close() {
    this.readyState = 3;
  }
}

const handlers: TermHandlers = { onReset() {}, onData() {}, onPicture() {}, onPicturePlace() {}, onPictureGone() {}, onPictures() {}, onClosed() {}, onConnection() {} };

beforeEach(() => {
  Socket.all = [];
  vi.stubGlobal("WebSocket", Socket);
});
afterEach(() => vi.unstubAllGlobals());

it("names no size where the screen has none to tell", () => {
  const link = termSocket("%0", "fit", () => ({ cols: NaN, rows: NaN }), handlers);
  expect(Socket.all[0].url).not.toMatch(/cols|rows|NaN/);
  link.close();
});

it("sends what was typed before the first connection was there", () => {
  const link = termSocket("%0", "fit", () => null, handlers);
  const keys = [new Uint8Array([97]), new Uint8Array([13])];
  keys.forEach((key) => link.send(key));
  Socket.all[0].open();
  expect(Socket.all[0].sent).toEqual(keys);
  link.close();
});

it("lets go of the connection while paused and opens one again, keeping what was typed for it", () => {
  const link = termSocket("%0", "fit", () => ({ cols: 80, rows: 24 }), handlers);
  Socket.all[0].open();
  link.pause();
  expect(Socket.all[0].readyState).toBe(3);
  // Nothing brings it back but being seen.
  window.dispatchEvent(new Event("online"));
  document.dispatchEvent(new Event("visibilitychange"));
  expect(Socket.all).toHaveLength(1);
  link.resume();
  link.resume();
  expect(Socket.all).toHaveLength(2);
  const key = new Uint8Array([97]);
  link.send(key);
  Socket.all[1].open();
  expect(Socket.all[1].sent).toEqual([key]);
  link.close();
});

it("keeps nothing typed for a connection that was lost", () => {
  vi.useFakeTimers();
  const link = termSocket("%0", "fit", () => null, handlers);
  Socket.all[0].open();
  Socket.all[0].onclose?.({ code: 1006 });
  link.send(new Uint8Array([97]));
  vi.advanceTimersByTime(300);
  Socket.all[1].open();
  expect(Socket.all[1].sent).toEqual([]);
  link.close();
  vi.useRealTimers();
});
