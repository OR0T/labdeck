import type { ReactNode } from "react";
import type { App } from "./windows";
import "./marks.css";

/** Each application's mark, drawn for labdeck: simple strokes on its own colour. */
const MARKS: Record<App, ReactNode> = {
  terminal: <path d="M5 8l4 4-4 4M12 16h7" />,
  files: <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />,
  machine: <path d="M5 19V11M10 19V5M15 19v-6M20 19V8" />,
  reviews: <path d="M4 6.5a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-7l-4 3.5v-3.5H6a2 2 0 0 1-2-2zM8.5 10.5l2.5 2.5 4.5-5" />,
  papers: <path d="M7 3.5h7l4 4V19a1.5 1.5 0 0 1-1.5 1.5h-9.500A1.5 1.5 0 0 1 5.500 19V5A1.5 1.5 0 0 1 7 3.5zM14 3.500V8h4M8.500 12h7M8.500 15.500h7" />,
  programs: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
      <path d="M3.5 9h17M7.5 6.8h.01M10.5 6.8h.01" />
      <rect x="7" y="12" width="4.5" height="4.5" rx="0.8" />
      <path d="M14 12.5h3.5M14 16h3.5" />
    </>
  ),
  agents: (
    <>
      <circle cx="6" cy="12" r="2.3" />
      <circle cx="18" cy="5.5" r="2" />
      <circle cx="18" cy="12" r="2" />
      <circle cx="18" cy="18.5" r="2" />
      <path d="M8.3 12H16M8 10.8l8.3-4.3M8 13.2l8.3 4.3" />
    </>
  ),
  settings: (
    <>
      <path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="12" r="2" />
      <circle cx="17" cy="17" r="2" />
    </>
  ),
};

export function Mark({ app }: { app: App }) {
  return (
    <span className="app-mark" data-app={app} aria-hidden="true">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.800" strokeLinecap="round" strokeLinejoin="round">
        {MARKS[app]}
      </svg>
    </span>
  );
}
