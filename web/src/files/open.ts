// A file opened outside the page: in a tab of the browser's own, or as a download. Neither
// address holds the device key. A page in a tab could send its address on as the Referer of a
// link inside it, and the browser keeps the address of a download in its list.

import { api, withKey } from "../api";
import { contentUrl } from "./format";

/** How long the page keeps the copy it made for a tab. */
const COPY_KEPT_MS = 60_000;

/** Opens the file in a new tab from a copy made in the page. */
export async function openInTab(path: string) {
  // Opened now, while the tap still counts, and filled once the copy is made.
  const tab = window.open("", "_blank");
  try {
    const response = await fetch(contentUrl(path), { headers: withKey(), credentials: "same-origin" });
    if (!response.ok) throw new Error(String(response.status));
    const ct = (response.headers.get("content-type") ?? "").split(";")[0].trim().toLowerCase();
    const safeType = ct === "application/pdf" ? "application/pdf" : "application/octet-stream";
    const copy = URL.createObjectURL(new Blob([await response.arrayBuffer()], { type: safeType }));
    // The tab has read it by then; the page need not hold the file any longer.
    setTimeout(() => URL.revokeObjectURL(copy), COPY_KEPT_MS);
    if (!tab) return void window.open(copy, "_blank");
    tab.opener = null;
    tab.location.href = copy;
  } catch {
    tab?.close();
  }
}

/** Downloads the file by an address with a ticket the server takes once. */
export async function download(path: string, go: (url: string) => void = (url) => window.location.assign(url)) {
  const { ticket } = await api.post<{ ticket: string }>("/api/files/ticket", { path });
  go(`${contentUrl(path, true)}&ticket=${encodeURIComponent(ticket)}`);
}
