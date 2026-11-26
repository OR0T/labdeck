import { useEffect, useState } from "react";
import { api } from "../api";

const USAGE_EVERY_MS = 30_000;

export interface Tool {
  name: string;
  plan: string;
  at: number;
  failed: boolean;
  windows: { window: string; used: number; resets_at: number | null }[];
}

/** How much of the AI subscriptions is used; asked for again every half minute while the page can be seen. */
export function useUsage() {
  const [tools, setTools] = useState<Tool[]>([]);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    let over = false;
    // What was shown stays when an answer does not come: these numbers change slowly.
    const ask = () => void api.get<{ tools: Tool[] }>("/api/usage").then((found) => !over && setTools(found.tools), () => undefined);
    const pace = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      ask();
      timer = setInterval(ask, USAGE_EVERY_MS);
    };
    pace();
    document.addEventListener("visibilitychange", pace);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", pace);
    };
  }, []);
  return tools;
}
