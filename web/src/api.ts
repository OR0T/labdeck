// Talking to the labdeck server.

export type AgentState = "question" | "permission" | "done" | "working";

export interface Agent {
  kind: "claude";
  state: AgentState;
  /** One line: the question asked, the tool waiting, or how the answer began. */
  summary: string;
  /** Seconds since the epoch when its transcript was last written to. */
  since: number;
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
      prompts: { question: string; options: { label: string; description: string }[] }[];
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
  ) {
    super(message);
  }
}

/** Fired when the server says this browser is not signed in (any more). */
export const UNAUTHORIZED = "labdeck:unauthorized";

// Wrong passwords also answer 401 on these, and that is not "signed out".
const PASSWORD_PATHS = ["/api/auth/login", "/api/auth/setup", "/api/auth/password", "/api/auth/totp/confirm", "/api/auth/totp/off"];

async function request<T>(method: string, path: string, body?: unknown, keepalive = false): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, {
      method,
      credentials: "same-origin",
      keepalive,
      headers: body === undefined ? undefined : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ApiError(0, "offline", "서버에 닿지 않습니다. 연결을 확인해 주세요.");
  }
  if (response.status === 401 && !PASSWORD_PATHS.includes(path)) {
    window.dispatchEvent(new Event(UNAUTHORIZED));
  }
  if (!response.ok) {
    let code = "error";
    let message = `요청이 실패했습니다 (${response.status}).`;
    try {
      const data = await response.json();
      code = data.error ?? code;
      message = data.message ?? message;
    } catch {
      // not a JSON body; keep the generic message
    }
    throw new ApiError(response.status, code, message);
  }
  if (response.status === 204) return undefined as T;
  const text = await response.text();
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
