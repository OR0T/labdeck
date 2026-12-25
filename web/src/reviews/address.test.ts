import { expect, it } from "vitest";
import { framed, letsIn, relayBase, relays, reviewUrl, shortFolder, toolAddress } from "./address";

it("addresses a review server by the name the app itself was opened with", () => {
  expect(reviewUrl("localhost", 8774, "/")).toBe("http://localhost:8774/");
  expect(reviewUrl("127.0.0.1", 8775, "/?artifact=my%20slides")).toBe("http://127.0.0.1:8775/?artifact=my%20slides");
  // A path that could name another host is not used.
  expect(reviewUrl("localhost", 8774, "@evil.example/")).toBe("http://localhost:8774/");
  expect(reviewUrl("localhost", 8774, "")).toBe("http://localhost:8774/");
});

it("names a tool under labdeck's own port", () => {
  expect(relayBase("p8785-abc", "8770")).toBe("http://p8785-abc.labdeck.localhost:8770");
});

it("shortens a folder to its last two parts", () => {
  expect(shortFolder("/home/me/work/papers/fusion cell")).toBe("…/papers/fusion cell");
  expect(shortFolder("/work/talks")).toBe("/work/talks");
  expect(shortFolder("/work/talks/")).toBe("/work/talks");
  expect(shortFolder(null)).toBe("");
});

it("relays wherever the app was opened as this machine itself", () => {
  // Over `ssh -L` the app is localhost, and only its own port is forwarded.
  expect(["labdeck.localhost", "localhost", "127.0.0.1"].map(relays)).toEqual([true, true, true]);
  expect(["10.0.0.5", "lab.example.com", "evil-localhost"].map(relays)).toEqual([false, false, false]);
});

it("opens a tool where the server says it is", () => {
  // On the machine itself: the relay name under the app's own port.
  expect(toolAddress({ name: "p8774-abc" }, "localhost", "8770", "/?a=1")).toBe("http://p8774-abc.labdeck.localhost:8770/?a=1");
  // Outside: the tool's own tunnel, once it is up.
  expect(toolAddress({ state: "on", url: "https://some-words.trycloudflare.com" }, "x.trycloudflare.com", "", "/#/paper/3")).toBe("https://some-words.trycloudflare.com/#/paper/3");
  // Or at a port of the app's own name.
  expect(toolAddress({ state: "on", url: "https://deck.example.com:8443" }, "deck.example.com", "", "/?a=1")).toBe("https://deck.example.com:8443/?a=1");
  expect(toolAddress({ state: "starting" }, "x.trycloudflare.com", "", "/")).toBe("wait");
  // A relay name is of no use under another host name, and an address that is not https is not opened.
  expect(toolAddress({ name: "p8774-abc" }, "x.trycloudflare.com", "", "/")).toBeNull();
  expect(toolAddress({ state: "on", url: "javascript:alert(1)" }, "x.trycloudflare.com", "", "/")).toBeNull();
  expect(toolAddress({ state: "on", url: "https://some-words.trycloudflare.com" }, "x.trycloudflare.com", "", "@evil.example/")).toBe("https://some-words.trycloudflare.com/");
});

it("tells a page of the html-mcp family that it is inside labdeck, and leaves any other as it is", () => {
  expect(framed("http://p1-ab.labdeck.localhost:8770/", true)).toBe("http://p1-ab.labdeck.localhost:8770/?embedded=1");
  expect(framed("http://localhost:7391/?artifact=my%20slides", true)).toBe("http://localhost:7391/?artifact=my+slides&embedded=1");
  expect(framed("https://x.trycloudflare.com/#top", true)).toBe("https://x.trycloudflare.com/?embedded=1#top");
  expect(framed("http://localhost:7391/", false)).toBe("http://localhost:7391/");
});

it("counts the app as let in whatever its port on this machine, and exactly outside", () => {
  const frames = ["http://labdeck.localhost:8770", "https://deck.example.com"];
  expect(["http://localhost:8771", "http://127.0.0.1:8770", "http://labdeck.localhost:8800"].map((origin) => letsIn(frames, origin))).toEqual([true, true, true]);
  expect(letsIn(["http://localhost:*"], "http://localhost:8771")).toBe(true);
  expect(letsIn(["http://elsewhere.example:8770", "https://localhost:8770"], "http://localhost:8771")).toBe(false);
  expect(letsIn(undefined, "http://localhost:8770")).toBe(false);
  expect(letsIn(frames, "https://deck.example.com")).toBe(true);
  expect(letsIn(frames, "https://deck.example.com:8443")).toBe(false);
});
