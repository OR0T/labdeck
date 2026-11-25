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
 * The tool's name under labdeck's own port. Every `*.localhost` name is this machine, so
 * the tool is reached through the one port that is forwarded, with an origin of its own.
 */
export function relayBase(port: number, appPort: string): string {
  return `http://p${port}.${RELAY_HOST}:${appPort}`;
}

/** The last two parts of a folder, enough to tell projects apart on a narrow screen. */
export function shortFolder(path: string | null): string {
  if (!path) return "";
  const parts = path.split("/").filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : `/${parts.join("/")}`;
}
