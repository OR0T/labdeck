import { useEffect, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { api } from "../api";
import { strings } from "../strings";
import { listed, type Listed, type Review } from "./Reviews";
import "../session/session.css";

const t = strings.reviews;
const EVERY_MS = 10_000;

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
