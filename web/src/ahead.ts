// The parts of the app that come when a screen is first opened are fetched ahead, once the first
// screen has settled: into the browser's own store only, so none of them runs or takes memory
// until it is opened. After an update that store is empty again, and a window would open late.

/** How long after the page came: by then it has what it shows. */
const SETTLED_MS = 3000;

/** Optional screens with a local fallback can handle the very error Vite reports. */
export const recoveredLoads = new WeakSet<Error>();

/** Fetches one part after another, so that what the owner asks for meanwhile goes first. */
export async function fetchAhead(get: typeof fetch = fetch): Promise<void> {
  try {
    const parts = (await (await get("/ahead.json")).json()) as string[];
    // Read to the end: only then does the browser keep it.
    for (const part of parts) await (await get(part, { priority: "low" })).arrayBuffer();
  } catch {
    // Fetched when its screen is opened.
  }
}

export const startAhead = () => window.addEventListener("load", () => setTimeout(() => void fetchAhead(), SETTLED_MS));
