import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api } from "../api";
import { FrontContext, tabKey } from "../shell/front";
import { strings } from "../strings";
import { listed, type Listed, type Review } from "./Reviews";
import "../session/session.css";

const t = strings.reviews;
const EVERY_MS = 10_000;

/** What is reviewed as tabs over the one that is open, as the terminal has its sessions. */
export function ReviewTabs({ port, path, children }: { port: number; path: string; children?: ReactNode }) {
  const [docs, setDocs] = useState<Listed[]>([]);
  const navigate = useNavigate();
  const front = useContext(FrontContext);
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

  const tos = useRef<string[]>([]);
  tos.current = docs.map((doc) => doc.to);
  useEffect(() => {
    if (!front) return;
    const key = (event: KeyboardEvent) => {
      const to = tos.current[tabKey(event) - 1];
      if (!to) return;
      event.preventDefault();
      event.stopPropagation();
      navigate(to, { replace: true });
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [front, navigate]);

  return (
    <header className="session-tabs">
      <Link className="head-btn" to="/reviews" aria-label={t.title} title={t.title}>
        ‹
      </Link>
      <div role="tablist" aria-label={t.title}>
        {docs.map((doc, index) => (
          <Link
            key={doc.to}
            role="tab"
            aria-selected={doc.review.port === port && (doc.item?.path ?? "/") === path}
            className="session-tab"
            title={index < 9 ? `⌘${index + 1}` : undefined}
            to={doc.to}
            replace
          >
            <span className="ellipsis">{doc.name}</span>
          </Link>
        ))}
      </div>
      {children}
    </header>
  );
}
