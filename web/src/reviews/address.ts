// Where a review server is, seen from this device.

/**
 * The review server's own address. It answers only under its own name and port, so it is
 * opened there directly, with the host name the app itself was opened with.
 */
export function reviewUrl(hostname: string, port: number, artifact: string | null): string {
  return `http://${hostname}:${port}/${artifact ? `?artifact=${encodeURIComponent(artifact)}` : ""}`;
}

/** The last two parts of a folder, enough to tell projects apart on a narrow screen. */
export function shortFolder(path: string | null): string {
  if (!path) return "";
  const parts = path.split("/").filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : `/${parts.join("/")}`;
}
