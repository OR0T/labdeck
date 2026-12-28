// Talking to the labdeck server.

import { readPref, writePref } from "./prefs";

export type AgentState = "question" | "permission" | "done" | "working";
export type AgentKind = "claude" | "codex";

export interface Agent {
  kind: AgentKind;
  session_id?: string;
  process_id?: string;
  state: AgentState;
  /** One line: the question asked, the tool waiting, or how the answer began. */
  summary: string;
  /** Seconds since the epoch when its transcript was last written to. */
  since: number;
  /** How many commands it left running when its turn ended. */
  background: number;
}

export interface Pane {
  id: string;
  index: number;
  command: string;
  path: string;
  width: number;
  height: number;
  /** Where the pane starts inside its window, in cells. */
  left: number;
  top: number;
  active: boolean;
  dead: boolean;
  agent: Agent | null;
}

export interface TmuxWindow {
  id: string;
  index: number;
  name: string;
  active: boolean;
  activity: number;
  /** In cells. */
  width: number;
  height: number;
  /** One pane fills the window for now (tmux's own zoom). */
  zoomed: boolean;
  panes: Pane[];
}

export interface Session {
  id: string;
  name: string;
  activity: number;
  windows: TmuxWindow[];
}

export interface Snapshot {
  sessions: Session[];
}

export interface ToolResult {
  text: string;
  truncated: boolean;
  error: boolean;
  /** Pictures that came back with the result, by their place in the transcript. */
  images?: { at: number; block: number; part: number }[];
}

export interface DiffPart {
  path: string;
  old: string;
  new: string;
}

interface ItemBase {
  id: string;
  ts: string | null;
}

export type Item =
  | (ItemBase & { kind: "user" | "assistant" | "thinking"; text: string })
  /** A picture the user sent; it is fetched from its place in the transcript. */
  | (ItemBase & { kind: "image"; image: { at: number; block: number } })
  | (ItemBase & {
      kind: "tool";
      name: string;
      summary: string;
      input: unknown;
      result: ToolResult | null;
      diff: DiffPart[] | null;
    })
  | (ItemBase & {
      kind: "question";
      prompts: { id?: string; question: string; options: { label: string; description: string }[] }[];
      answered: boolean;
      /** What was picked, by question, once answered. */
      answers?: Record<string, string>;
    });

/** A later addition to an item already shown: a tool's result, or a question being answered. */
export interface ItemPatch {
  id: string;
  patch: true;
  result: ToolResult & { answers?: Record<string, string> };
  answered: true;
}

export interface Conversation {
  available: boolean;
  state: AgentState | null;
  items: Item[];
  before: number | null;
}

export interface Device {
  id: number;
  label: string;
  created: number;
  seen: number;
  current: boolean;
}

export interface SavedCommand {
  id: number;
  text: string;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly conflicts?: string[],
  ) {
    super(message);
  }
}

/** Fired when the server says this browser is not signed in (any more). */
export const UNAUTHORIZED = "labdeck:unauthorized";

/** The header the device key goes in. The cookie reaches every port of `localhost`, and a
 *  program on another port could use it; the key is kept in this origin's storage, which no
 *  other port can read, and the server takes the two together only. */
const KEY_HEADER = "x-labdeck-key";
/** The key while storage cannot keep it (a private window): it lasts until the page is left. */
let held = "";

function deviceKey(): string {
  return readPref("device-key", held);
}

/** `url` with the device key, for what cannot carry a header: an image, a link, a socket. */
export const keyed = (url: string) => `${url}${url.includes("?") ? "&" : "?"}key=${encodeURIComponent(deviceKey())}`;

/** The headers every request to the server carries, and `more`. */
export const withKey = (more: Record<string, string> = {}) => ({ ...more, [KEY_HEADER]: deviceKey() });

const unreached = () => new ApiError(0, "offline", "서버에 닿지 않습니다. 연결을 확인해 주세요.");

// Wrong passwords also answer 401 on these, and that is not "signed out".
const PASSWORD_PATHS = ["/api/auth/login", "/api/auth/setup", "/api/auth/password", "/api/auth/totp/confirm", "/api/auth/totp/off"];

/** Longer than an answer takes the server to make, but for these: a large file is read whole first. */
const SLOW = /^\/api\/files\/(gds|office)\b/;
/** A connection that died unnoticed, as one does while a tablet sleeps, would else leave what waits
 *  for it waiting. */
const GET_MS = 90_000;

async function request<T>(method: string, path: string, body?: unknown, keepalive = false): Promise<T> {
  if (method !== "GET" || SLOW.test(path)) return ask(method, path, body, keepalive);
  const late = new AbortController();
  const timer = setTimeout(() => late.abort(), GET_MS);
  try {
    return await ask<T>(method, path, body, keepalive, late.signal);
  } finally {
    clearTimeout(timer);
  }
}

async function ask<T>(method: string, path: string, body?: unknown, keepalive = false, signal?: AbortSignal): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, {
      method,
      credentials: "same-origin",
      keepalive,
      signal,
      headers: withKey(body === undefined ? {} : { "content-type": "application/json" }),
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw unreached();
  }
  // A sign-in answers with the key of the new device.
  const given = response.headers.get(KEY_HEADER);
  if (given) {
    held = given;
    writePref("device-key", given);
  }
  if (response.status === 401 && !PASSWORD_PATHS.includes(path)) {
    window.dispatchEvent(new Event(UNAUTHORIZED));
  }
  if (!response.ok) {
    let code = "error";
    let message = `요청이 실패했습니다 (${response.status}).`;
    let conflicts: string[] | undefined;
    try {
      const data = await response.json();
      code = data.error ?? code;
      message = data.message ?? message;
      if (Array.isArray(data.conflicts)) conflicts = data.conflicts.map(String);
    } catch {
      // not a JSON body; keep the generic message
    }
    throw new ApiError(response.status, code, message, conflicts);
  }
  if (response.status === 204) return undefined as T;
  const text = await response.text().catch(() => {
    throw unreached();
  });
  return (text ? JSON.parse(text) : undefined) as T;
}

export const api = {
  get: <T>(path: string) => request<T>("GET", path),
  post: <T = void>(path: string, body?: unknown) => request<T>("POST", path, body ?? {}),
  /** `keepalive` lets a small request finish after the page is left. */
  put: <T = void>(path: string, body: unknown, keepalive = false) => request<T>("PUT", path, body, keepalive),
  patch: <T = void>(path: string, body?: unknown) => request<T>("PATCH", path, body ?? {}),
  del: <T = void>(path: string) => request<T>("DELETE", path),
};

/** tmux ids start with `%`, `@` or `$`, which must be escaped inside an address. */
export const idPath = (id: string) => encodeURIComponent(id);
