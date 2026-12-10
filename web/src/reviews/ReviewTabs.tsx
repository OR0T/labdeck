import { useEffect, useState, type ReactNode } from "react";
import { readPref, writePref } from "../prefs";
import { Link } from "react-router-dom";
import { api } from "../api";
import { strings } from "../strings";
import { listed, type Listed, type Review } from "./Reviews";
import "../session/session.css";

const t = strings.reviews;
const EVERY_MS = 10_000;
const PINNED = "review-tabs-pinned";
const PINNED_CHANGED = "labdeck:review-tabs-pinned";

/** Whether the tabs over a document stay down instead of waiting as an edge: one choice for
 *  every document's window on this device, so the others follow when one is changed. */
export function usePinnedTabs(): [boolean, () => void] {
  const [pinned, setPinned] = useState(() => readPref<boolean>(PINNED, false) === true);
  useEffect(() => {
    const follow = () => setPinned(readPref<boolean>(PINNED, false) === true);
    window.addEventListener(PINNED_CHANGED, follow);
    return () => window.removeEventListener(PINNED_CHANGED, follow);
  }, []);
  const toggle = () => {
    writePref(PINNED, !pinned);
    setPinned(!pinned);
    window.dispatchEvent(new Event(PINNED_CHANGED));
  };
  return [pinned, toggle];
}

/** The pin at the end of the tabs: down, they stay; up, they wait as an edge. Only a mouse
 *  has the edge, so only a mouse has the pin. */
export function PinTabs({ pinned, toggle }: { pinned: boolean; toggle: () => void }) {
  return (
    <button type="button" className="head-btn tabs-pin" aria-pressed={pinned} aria-label={t.pinTabs} title={t.pinTabs} onClick={toggle}>
      <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true">
        <path d="M6 1.5h4l-.6 4.2 2.6 2.6v1.2H8.6V15h-1.2V9.5H4V8.3l2.6-2.6z" fill={pinned ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.2" strokeLinejoin="round" />
      </svg>
    </button>
  );
}

/** The documents of the open one's tool as tabs over it: TeX with TeX, HTML with HTML, as the
 *  same paper can be under both. The browser keeps its own keys for tabs. */
export function ReviewTabs({ port, path, mark, children }: { port: number; path: string; mark: string | null; children?: ReactNode }) {
  const [docs, setDocs] = useState<Listed[]>([]);
  useEffect(() => {
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<Review[]>("/api/reviews").then((found) => !over && setDocs(listed(found)), () => undefined);
    ask();
    const timer = setInterval(ask, EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, []);

  const open = (doc: Listed) => doc.review.port === port && (doc.item?.path ?? "/") === path;
  // A window kept from before the mark was in the address finds its group by the document itself.
  const group = mark ?? docs.find(open)?.mark ?? null;
  const tabs = docs.filter((doc) => doc.mark === group);
  return (
    <header className="session-tabs review-tabs">
      <Link className="head-btn" to="/reviews" aria-label={t.title} title={t.title}>
        ‹
      </Link>
      {group && <span className="review-mark">{group}</span>}
      <div role="tablist" aria-label={group ?? t.title}>
        {tabs.map((doc) => (
          <Link key={doc.to} role="tab" aria-selected={open(doc)} className="session-tab" to={doc.to} replace>
            <span className="ellipsis">{doc.name}</span>
          </Link>
        ))}
      </div>
      {children}
    </header>
  );
}
