export interface XpraAvailability {
  available: boolean;
  path: string | null;
  version: string | null;
  major: number | null;
  html_dir: string | null;
  reason: string | null;
  install_hint: string | null;
}

export interface WindowInfo {
  wid: number;
  title: string;
  class_name: string;
  pid: number | null;
  pane: string | null;
}

interface Place {
  session: string;
  window: string;
  pane: string;
}

export interface Workspace {
  id: string;
  name: string;
  created_at: number;
  folder: string;
  terminal: Place | null;
  /** Older servers have no version and cannot replace a running agent. */
  agent: (Place & { kind: string; alive: boolean; version?: string }) | null;
  display: { state: "starting" | "on" | "failed" | "off"; number: number | null; why: string | null; needs_terminal?: boolean };
  windows: WindowInfo[];
  memory_bytes: number;
  /** `used`: how many seconds ago anybody last used the agent's tools here; null: never. */
  control: { paused: boolean; state: "idle" | "acting" | "waiting"; what: string | null; at: number | null; used: number | null };
}

export interface ProgramFavourite {
  id: number;
  name: string;
  line: string;
}

export interface ProgramsOverview {
  xpra: XpraAvailability;
  home: string;
  agents: { kind: string; available: boolean; path: string | null }[];
  workspaces: Workspace[];
  favourites: ProgramFavourite[];
  /** The one session shared by all programs before there were workspaces, until it is closed. */
  old_session: { display: string; windows: WindowInfo[] } | null;
}
