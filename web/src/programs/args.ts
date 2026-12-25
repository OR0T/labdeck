/** Human-readable memory size (independent of web/src/files). */
export function formatMemory(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** Build the xpra HTML5 client URL with hardened options and Retina DPR width override. `attempt`
 *  comes back with what the page in the frame tells, so that an earlier one is not taken for it. */
export function buildXpraUrl(
  baseUrl: string,
  options: { width: number; dpr: number; swapKeys: boolean; layout: "us" | "kr"; attempt: number },
): string {
  const url = new URL(baseUrl);
  url.pathname = "/index.html";
  url.searchParams.set("floating_menu", "false");
  url.searchParams.set("sound", "false");
  url.searchParams.set("printing", "false");
  url.searchParams.set("file_transfer", "false");
  url.searchParams.set("clipboard", "true");
  url.searchParams.set("reconnect", "false");
  url.searchParams.set("steal", "true");
  url.searchParams.set("encoding", "webp");
  url.searchParams.set("bandwidth_limit", "0");
  url.searchParams.set("swap_keys", options.swapKeys ? "true" : "false");
  url.searchParams.set("keyboard_layout", options.layout);
  url.searchParams.set("labdeck_try", String(options.attempt));
  const effectiveDpr = Math.min(Math.max(options.dpr || 1, 1), 2);
  if (options.width > 0 && effectiveDpr > 1) {
    const overrideWidth = Math.min(3840, Math.round(options.width * effectiveDpr));
    url.searchParams.set("override_width", String(overrideWidth));
  }
  return url.toString();
}
