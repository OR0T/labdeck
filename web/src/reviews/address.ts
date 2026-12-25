// Where a review server is, seen from this device.

/**
 * The review server's own address. It answers only under its own name and port, so it is
 * opened there directly, with the host name the app itself was opened with.
 */
export function reviewUrl(hostname: string, port: number, path: string): string {
  return `http://${hostname}:${port}${path.startsWith("/") ? path : "/"}`;
}

/** The name under which the app and the tools it relays are one site. */
export const RELAY_HOST = "labdeck.localhost";

/**
 * Whether the app was opened as this machine itself, so that a `*.localhost` name reaches the
 * same port: over `ssh -L` the app is plain localhost and only its own port is forwarded.
 */
export function relays(hostname: string): boolean {
  return hostname === RELAY_HOST || hostname === "localhost" || hostname === "127.0.0.1";
}

/**
 * Whether a tool whose pages name `frames` as the pages that may hold them lets the app at
 * `origin` do so. As this machine itself the app can be at another port than the server's (the
 * Mac app where 8770 is taken), and the relay lets any of its ports in where one is named.
 */
export function letsIn(frames: string[] | undefined, origin: string): boolean {
  if (!frames) return false;
  if (!relays(new URL(origin).hostname)) return frames.includes(origin);
  return frames.some((frame) => /^http:\/\/(labdeck\.localhost|localhost|127\.0\.0\.1):(\d+|\*)$/.test(frame));
}

/**
 * The tool's address under labdeck's own port, from the name the server gave this device for
 * it. Every `*.localhost` name is this machine, so the tool is reached through the one port
 * that is forwarded, with an origin of its own.
 */
export function relayBase(name: string, appPort: string): string {
  return `http://${name}.${RELAY_HOST}:${appPort}`;
}

/** What the server answers when a tool is asked for. */
export interface Opened {
  /** On the machine itself: the tool's relay name. */
  name?: string;
  /** Outside: whether the tool's own port or tunnel is up, and its address. */
  state?: string;
  url?: string;
}

/** Where the tool's page is, "wait" while its tunnel is coming up, null when the answer is of no use here. */
export function toolAddress(opened: Opened, hostname: string, appPort: string, path: string): string | null {
  const rest = path.startsWith("/") ? path : "/";
  if (opened.name) return relays(hostname) ? `${relayBase(opened.name, appPort)}${rest}` : null;
  if (opened.state === "starting") return "wait";
  if (opened.state === "on" && opened.url && /^https:\/\/[a-z0-9.-]+(:\d+)?$/.test(opened.url)) return `${opened.url}${rest}`;
  return null;
}

/** The last two parts of a folder, enough to tell projects apart on a narrow screen. */
export function shortFolder(path: string | null): string {
  if (!path) return "";
  const parts = path.split("/").filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : `/${parts.join("/")}`;
}

/** The address a tool's page is framed at. A page of the html-mcp family is told it is inside
 *  labdeck (`embedded=1`), so it draws its own tabs, the artifacts, as a level under labdeck's. */
export function framed(url: string, embedded: boolean): string {
  if (!embedded) return url;
  const address = new URL(url);
  address.searchParams.set("embedded", "1");
  return address.toString();
}
