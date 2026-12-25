import { afterEach, describe, expect, it, vi } from "vitest";
import { writePref } from "../prefs";
import { download, openInTab } from "./open";

afterEach(() => vi.unstubAllGlobals());

describe("opening a file outside the page", () => {
  it("a new tab gets a copy made in the page, whose address holds no key", async () => {
    writePref("device-key", "K3");
    const fetched = vi.fn(async (_url: string, _init?: RequestInit) => new Response("%PDF", { headers: { "content-type": "application/pdf" } }));
    vi.stubGlobal("fetch", fetched);
    const tab = { location: { href: "" }, opener: {} as unknown, close: vi.fn() };
    vi.stubGlobal("open", vi.fn(() => tab));
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: vi.fn(() => "blob:http://localhost/copy") }));
    await openInTab("/papers/a.pdf");
    expect(fetched.mock.calls[0][0]).toBe("/api/files/content?path=%2Fpapers%2Fa.pdf");
    expect(new Headers(fetched.mock.calls[0][1]?.headers).get("x-labdeck-key")).toBe("K3");
    expect(tab.location.href).toBe("blob:http://localhost/copy");
    expect(tab.opener).toBeNull();
  });

  it("the copy is let go a minute after the tab has it", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("fetch", vi.fn(async () => new Response("%PDF", { headers: { "content-type": "application/pdf" } })));
    vi.stubGlobal("open", vi.fn(() => ({ location: { href: "" }, opener: null, close: vi.fn() })));
    const revoked = vi.fn();
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: vi.fn(() => "blob:http://localhost/copy2"), revokeObjectURL: revoked }));
    await openInTab("/papers/b.pdf");
    vi.advanceTimersByTime(59_000);
    expect(revoked).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1_000);
    expect(revoked).toHaveBeenCalledWith("blob:http://localhost/copy2");
    vi.useRealTimers();
  });

  it("a download goes by a ticket good once, not by the key", async () => {
    writePref("device-key", "K4");
    const fetched = vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify({ ticket: "T1" }), { status: 200 }));
    vi.stubGlobal("fetch", fetched);
    const go = vi.fn();
    await download("/w.pt", go);
    expect(fetched.mock.calls[0][0]).toBe("/api/files/ticket");
    expect(go).toHaveBeenCalledWith("/api/files/content?path=%2Fw.pt&download=1&ticket=T1");
  });
});
