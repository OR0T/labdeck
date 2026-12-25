import { useEffect, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { api } from "../api";
import { applyOrder, dragShiftFor, reorderList } from "../shell/spaces";
import { useRowReorder, useSavedOrder } from "../shell/useRowReorder";
import { strings } from "../strings";
import { listed, type Listed, type Review } from "./Reviews";
import { useSeen } from "../shell/seen";
import "../session/session.css";

const t = strings.reviews;
const EVERY_MS = 10_000;
/** The documents of the open one's tool as tabs over it: TeX with TeX, HTML with HTML, as the
 *  same paper can be under both. The browser keeps its own keys for tabs. */
export function ReviewTabs({ port, path, mark, children }: { port: number; path: string; mark: string | null; children?: ReactNode }) {
  const [docs, setDocs] = useState<Listed[]>([]);
  const links = useRef<(HTMLAnchorElement | null)[]>([]);
  const seen = useSeen();
  useEffect(() => {
    if (!seen) return;
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<Review[]>("/api/reviews").then((found) => !over && setDocs(listed(found)), () => undefined);
    ask();
    const timer = setInterval(ask, EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, [seen]);

  const open = (doc: Listed) => doc.review.port === port && (doc.item?.path ?? "/") === path;
  // A window kept from before the mark was in the address finds its group by the document itself.
  const group = mark ?? docs.find(open)?.mark ?? null;
  const [savedOrder, saveOrder] = useSavedOrder(`tab-order.reviews.${group ?? "all"}`);
  const tabs = applyOrder(
    docs.filter((doc) => doc.mark === group),
    (doc) => doc.to,
    savedOrder,
  );

  const { drag, onItemPointerDown, consumeSuppressedClick } = useRowReorder({
    count: tabs.length,
    gap: 2,
    measure: () =>
      tabs.map((_, index) => {
        const rect = links.current[index]?.getBoundingClientRect();
        return rect ? { left: rect.left, width: rect.width } : { left: 0, width: 0 };
      }),
    onCommit: (from, to) => saveOrder(reorderList(tabs.map((doc) => doc.to), from, to)),
  });

  return (
    <header className="session-tabs review-tabs">
      <Link className="head-btn" to="/reviews" aria-label={t.title} title={t.title}>
        ‹
      </Link>
      {group && <span className="review-mark">{group}</span>}
      <div role="tablist" aria-label={group ?? t.title}>
        {tabs.map((doc, index) => {
          const dragged = drag?.from === index;
          const shift = drag ? dragShiftFor(index, drag.from, drag.to, drag.step) : 0;
          return (
            <Link
              key={doc.to}
              ref={(el) => {
                links.current[index] = el;
              }}
              role="tab"
              draggable={false}
              aria-selected={open(doc)}
              data-dragging={dragged || undefined}
              className="session-tab"
              to={doc.to}
              replace
              style={
                dragged
                  ? { transform: `translate3d(${drag!.dx}px, 0, 0)` }
                  : shift !== 0
                    ? { transform: `translate3d(${shift}px, 0, 0)` }
                    : undefined
              }
              onPointerDown={(event) => onItemPointerDown(index, event)}
              onClick={(event) => {
                if (consumeSuppressedClick()) event.preventDefault();
              }}
            >
              <span className="ellipsis">{doc.name}</span>
            </Link>
          );
        })}
      </div>
      {children}
    </header>
  );
}
