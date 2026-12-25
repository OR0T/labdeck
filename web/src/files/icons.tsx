// Consistent SVG icon set for file types and browser controls, themed with labdeck CSS tokens.

import type { ReactNode } from "react";
import { fileCategory, type FileCategory } from "./format";
import type { FileEntry } from "./types";

function Svg({ size = 18, className, children }: { size?: number; className?: string; children: ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.7}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={className}
    >
      {children}
    </svg>
  );
}

const DOC_OUTLINE = (
  <>
    <path d="M6 3.5h8l4 4v13a1.5 1.5 0 0 1-1.5 1.5h-10.5a1.5 1.5 0 0 1-1.5-1.5v-15.5a1.5 1.5 0 0 1 1.5-1.5z" />
    <path d="M14 3.5v4h4" />
  </>
);

export function FileTypeIcon({
  entry,
  size = 20,
}: {
  entry: Pick<FileEntry, "name" | "kind" | "symlink" | "broken">;
  size?: number;
}) {
  const cat: FileCategory = fileCategory(entry);
  const badge = entry.symlink ? (
    <g className={`fi-badge${entry.broken ? " broken" : ""}`}>
      <rect x="13" y="13" width="9" height="9" rx="2.5" fill="var(--surface)" stroke="currentColor" strokeWidth="1.5" />
      <path d="M15.8 19.2L19.4 15.6M16.4 15.6h3v3" strokeWidth="1.5" />
    </g>
  ) : null;

  if (cat === "dir") {
    return (
      <Svg size={size} className={`fi fi-dir${entry.broken ? " fi-broken" : ""}`}>
        <path
          d="M3.5 7.5a2 2 0 0 1 2-2h4.2l1.8 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"
          fill="currentColor"
          fillOpacity="0.16"
        />
        {badge}
      </Svg>
    );
  }

  return (
    <Svg size={size} className={`fi fi-${cat}${entry.broken ? " fi-broken" : ""}`}>
      {DOC_OUTLINE}
      {cat === "image" && (
        <>
          <circle cx="9.5" cy="11.5" r="1.2" fill="currentColor" stroke="none" />
          <path d="M6.5 18l3.5-3.5 2.5 2.5 2-2 3 3" />
        </>
      )}
      {cat === "pdf" && (
        <>
          <path d="M8 13h8" />
          <path d="M8 16.5h5" />
          <rect x="7.5" y="8.5" width="4" height="2.2" rx="0.5" fill="currentColor" stroke="none" />
        </>
      )}
      {cat === "code" && (
        <>
          <path d="M10 12.5l-2.2 2.2 2.2 2.2" />
          <path d="M14 12.5l2.2 2.2-2.2 2.2" />
        </>
      )}
      {cat === "markdown" && <path d="M7.5 17v-5l2.5 3 2.5-3v5M16 12v5m0 0l-1.5-1.5M16 17l1.5-1.5" />}
      {cat === "table" && (
        <>
          <rect x="7.5" y="11" width="9" height="7" rx="1" />
          <path d="M7.5 14.5h9M12 11v7" />
        </>
      )}
      {cat === "audio" && (
        <>
          <path d="M10 17V11l5-1v6" />
          <circle cx="8.8" cy="17" r="1.3" />
          <circle cx="13.8" cy="16" r="1.3" />
        </>
      )}
      {cat === "video" && <polygon points="10,11.5 15.5,14.7 10,17.9" fill="currentColor" stroke="none" />}
      {cat === "archive" && (
        <>
          <path d="M12 8.5v9" strokeDasharray="2 2" />
          <rect x="10" y="13" width="4" height="3.5" rx="0.8" />
        </>
      )}
      {cat === "text" && (
        <>
          <path d="M8.5 12h7" />
          <path d="M8.5 15h7" />
          <path d="M8.5 18h4.5" />
        </>
      )}
      {cat === "binary" && <circle cx="12" cy="14.5" r="2.2" />}
      {badge}
    </Svg>
  );
}

export const Icon = {
  back: () => (
    <Svg size={16}>
      <path d="M15 6l-6 6 6 6" />
    </Svg>
  ),
  forward: () => (
    <Svg size={16}>
      <path d="M9 6l6 6-6 6" />
    </Svg>
  ),
  up: () => (
    <Svg size={16}>
      <path d="M12 19V5M6 11l6-6 6 6" />
    </Svg>
  ),
  search: () => (
    <Svg size={15}>
      <circle cx="11" cy="11" r="6.5" />
      <path d="M16 16l4 4" />
    </Svg>
  ),
  list: () => (
    <Svg size={16}>
      <path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01" />
    </Svg>
  ),
  grid: () => (
    <Svg size={16}>
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.2" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.2" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.2" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.2" />
    </Svg>
  ),
  newFolder: () => (
    <Svg size={16}>
      <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
      <path d="M12 10.5v5M9.5 13h5" />
    </Svg>
  ),
  upload: () => (
    <Svg size={16}>
      <path d="M12 15V4M7.5 8.5L12 4l4.5 4.5" />
      <path d="M4.5 15.5v3a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-3" />
    </Svg>
  ),
  eye: () => (
    <Svg size={16}>
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6z" />
      <circle cx="12" cy="12" r="2.5" />
    </Svg>
  ),
  home: () => (
    <Svg size={16}>
      <path d="M4 10.5L12 4l8 6.5V19a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19z" />
      <path d="M9.5 20.5v-6h5v6" />
    </Svg>
  ),
  trash: () => (
    <Svg size={16}>
      <path d="M4 7h16M9.5 7V4.5h5V7M6.5 7l1 12.5a1.5 1.5 0 0 0 1.5 1.5h6a1.5 1.5 0 0 0 1.5-1.5L17.5 7" />
    </Svg>
  ),
  star: () => (
    <Svg size={16}>
      <path d="M12 3.8l2.5 5.1 5.6.8-4.1 4 1 5.6L12 16.6 7 19.3l1-5.6-4.1-4 5.6-.8z" />
    </Svg>
  ),
  clock: () => (
    <Svg size={16}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5v4.8l3.2 1.8" />
    </Svg>
  ),
  sidebar: () => (
    <Svg size={16}>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
      <path d="M9 4.5v15" />
    </Svg>
  ),
  rows: () => (
    <Svg size={16}>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
      <path d="M3.5 12h17" />
    </Svg>
  ),
  undo: () => (
    <Svg size={16}>
      <path d="M8 7H4v4" />
      <path d="M4.5 10.5A7.5 7.5 0 1 1 7 18.5" />
    </Svg>
  ),
  download: () => (
    <Svg size={16}>
      <path d="M12 4v11M7.5 10.5L12 15l4.5-4.5" />
      <path d="M4.5 16v2.5A1.5 1.5 0 0 0 6 20h12a1.5 1.5 0 0 0 1.5-1.5V16" />
    </Svg>
  ),
  info: () => (
    <Svg size={16}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5M12 8h.01" />
    </Svg>
  ),
  edit: () => (
    <Svg size={15}>
      <path d="M15.5 4.5l4 4L9 19H5v-4z" />
    </Svg>
  ),
  close: () => (
    <Svg size={16}>
      <path d="M6 6l12 12M18 6L6 18" />
    </Svg>
  ),
  plus: () => (
    <Svg size={15}>
      <path d="M12 5v14M5 12h14" />
    </Svg>
  ),
  more: () => (
    <Svg size={16}>
      <circle cx="5.5" cy="12" r="1.4" fill="currentColor" stroke="none" />
      <circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none" />
      <circle cx="18.5" cy="12" r="1.4" fill="currentColor" stroke="none" />
    </Svg>
  ),
  chevronLeft: () => (
    <Svg size={18}>
      <path d="M14.5 6l-6 6 6 6" />
    </Svg>
  ),
  chevronRight: () => (
    <Svg size={18}>
      <path d="M9.5 6l6 6-6 6" />
    </Svg>
  ),
  device: () => (
    <Svg size={16}>
      <rect x="3" y="4.5" width="13" height="10" rx="1.5" />
      <path d="M7 19h6M10 14.5V19" />
      <rect x="17.5" y="9" width="4.5" height="10" rx="1" />
    </Svg>
  ),
  lock: () => (
    <Svg size={16}>
      <rect x="5" y="10.5" width="14" height="9.5" rx="2" />
      <path d="M8 10.5V8a4 4 0 0 1 8 0v2.5" />
    </Svg>
  ),
  key: () => (
    <Svg size={16}>
      <circle cx="8" cy="15.5" r="4" />
      <path d="M11 12.5l8.5-8.5M16 7.5l3 3" />
    </Svg>
  ),
  globe: () => (
    <Svg size={16}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c3 2.5 3 14.5 0 17M12 3.5c-3 2.5-3 14.5 0 17" />
    </Svg>
  ),
  look: () => (
    <Svg size={16}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 3.5v17a8.5 8.5 0 0 0 0-17z" fill="currentColor" />
    </Svg>
  ),
  terminal: () => (
    <Svg size={16}>
      <rect x="3" y="4.5" width="18" height="15" rx="2" />
      <path d="M7 9.5l3 2.5-3 2.5M12.5 15h4" />
    </Svg>
  ),
  play: () => (
    <Svg size={16}>
      <path d="M8 5.5v13l10.5-6.5z" />
    </Svg>
  ),
  window: () => (
    <Svg size={16}>
      <rect x="3" y="4.5" width="18" height="15" rx="2" />
      <path d="M3 9h18" />
    </Svg>
  ),
  down: () => (
    <Svg size={16}>
      <path d="M12 5v14M6 13l6 6 6-6" />
    </Svg>
  ),
};
