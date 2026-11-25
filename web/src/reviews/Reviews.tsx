import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { strings } from "../strings";
import { shortFolder } from "./address";
import "../screens/screens.css";
import "./reviews.css";

const t = strings.reviews;
const EVERY_MS = 10_000;

interface Item {
  name: string;
  artifact: string | null;
  layout: string | null;
  open: number;
  busy: boolean;
}
interface Review {
  kind: "paper" | "pages";
  port: number;
  folder: string | null;
  items: Item[];
}

function kindOf(review: Review, item: Item | null): string {
  if (review.kind === "paper") return t.paper;
  if (item?.layout === "slides") return t.slides;
  if (item?.layout === "report") return t.report;
  return t.pages;
}

export function openPath(port: number, name: string, artifact: string | null): string {
  const query = new URLSearchParams({ port: String(port), name });
  if (artifact) query.set("artifact", artifact);
  return `/reviews/open?${query}`;
}

export default function Reviews() {
  const [reviews, setReviews] = useState<Review[] | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let over = false;
    let asking = false;
    const ask = () => {
      if (asking || document.visibilityState !== "visible") return;
      asking = true;
      api
        .get<Review[]>("/api/reviews")
        .then(
          (found) => {
            if (over) return;
            setReviews(found);
            setError("");
          },
          (e) => {
            if (!over) setError(e instanceof ApiError ? e.message : t.unreachable);
          },
        )
        .finally(() => {
          asking = false;
        });
    };
    ask();
    const timer = setInterval(ask, EVERY_MS);
    document.addEventListener("visibilitychange", ask);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", ask);
    };
  }, []);

  // A server that told nothing about itself is still one row, known by its port.
  const rows = (reviews ?? []).flatMap((review) =>
    review.items.length > 0 ? review.items.map((item) => ({ review, item: item as Item | null })) : [{ review, item: null }],
  );
  return (
    <div className="page reviews">
      <header className="page-head">
        <div>
          <h1>{t.title}</h1>
        </div>
      </header>
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {reviews && rows.length === 0 && <p className="empty-note">{t.none}</p>}
      {rows.length > 0 && (
        <div className="group">
          {rows.map(({ review, item }) => {
            const name = item?.name ?? t.port(review.port);
            return (
              <div className="review" data-testid="review" key={`${review.port}:${item?.artifact ?? ""}`}>
                <Link className="review-body" to={openPath(review.port, name, item?.artifact ?? null)}>
                  <span className="review-name ellipsis">{name}</span>
                  <span className="review-meta ellipsis">
                    {kindOf(review, item)}
                    {review.folder && ` · ${shortFolder(review.folder)}`} · <span className="num">{review.port}</span>
                  </span>
                </Link>
                {item?.busy && <span className="review-tag">{t.compiling}</span>}
                {item && item.open > 0 && <span className="review-tag open">{t.open(item.open)}</span>}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
