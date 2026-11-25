import { afterEach, describe, expect, it, vi } from "vitest";
import { api, ApiError, idPath, UNAUTHORIZED } from "./api";

function respond(status: number, body?: unknown) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(body === undefined ? null : JSON.stringify(body), { status })),
  );
}

afterEach(() => vi.unstubAllGlobals());

describe("api", () => {
  it("401_redirects_to_login", async () => {
    respond(401, { error: "unauthorized", message: "로그인이 필요합니다." });
    const seen = vi.fn();
    window.addEventListener(UNAUTHORIZED, seen);
    await expect(api.get("/api/tmux")).rejects.toMatchObject({ status: 401 });
    expect(seen).toHaveBeenCalledTimes(1);
    window.removeEventListener(UNAUTHORIZED, seen);
  });

  it("a wrong password is not treated as being signed out", async () => {
    respond(401, { error: "bad_password", message: "비밀번호가 틀렸습니다." });
    const seen = vi.fn();
    window.addEventListener(UNAUTHORIZED, seen);
    await expect(api.post("/api/auth/login", { password: "x" })).rejects.toMatchObject({ code: "bad_password" });
    expect(seen).not.toHaveBeenCalled();
    window.removeEventListener(UNAUTHORIZED, seen);
  });

  it("error_body_becomes_ApiError", async () => {
    respond(409, { error: "agent_gone", message: "끝났습니다." });
    const error = await api.post("/api/panes/%251/message", { text: "a" }).catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({ status: 409, code: "agent_gone", message: "끝났습니다." });
  });

  it("an error without a JSON body still has a message", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("<html>bad gateway</html>", { status: 502 })));
    const error = await api.get("/api/tmux").catch((e) => e);
    expect(error).toMatchObject({ status: 502, code: "error" });
    expect((error as Error).message).toContain("502");
  });

  it("a network failure becomes an offline error", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("failed"))));
    await expect(api.get("/api/tmux")).rejects.toMatchObject({ status: 0, code: "offline" });
  });

  it("204 resolves to undefined and JSON bodies are parsed", async () => {
    respond(204);
    expect(await api.post("/api/auth/logout")).toBeUndefined();
    respond(200, { sessions: [] });
    expect(await api.get("/api/tmux")).toEqual({ sessions: [] });
  });

  it("escapes tmux ids for use in an address", () => {
    expect(idPath("%12")).toBe("%2512");
    expect(idPath("$3")).toBe("%243");
  });
});
