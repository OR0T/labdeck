import { warm } from "./warm";
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { strings } from "../strings";
import { shortFolder } from "./address";
import "../screens/screens.css";
import "./reviews.css";

const t = strings.reviews;
const EVERY_MS = 10_000;

export interface Item {
  name: string;
  id: string | null;
  layout: string | null;
  open: number;
  busy: boolean;
  path: string;
}
export interface Review {
  tool: string;
  title: string;
  kind: string;
  port: number;
  folder: string | null;
  items: Item[];
}

/** The tables of the list, in the order they are shown. The reader is opened from the papers. */
const GROUPS = [
  { kind: "pages", title: t.pages },
  { kind: "paper", title: t.paper },
];

/** A server with one document is known by its folder; documents of one server by their own names. */
export function nameOf(review: Review, item: Item | null): string {
  const folder = review.items.length < 2 ? review.folder?.split("/").filter(Boolean).pop() : undefined;
  return folder ?? item?.name ?? review.title;
}

export function openPath(port: number, name: string, path: string, from?: "papers"): string {
  return `/reviews/open?${new URLSearchParams({ port: String(port), name, path, ...(from ? { from } : {}) })}`;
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
            warm(found.map((review) => review.port));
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
  const groups = GROUPS.map((group) => {
    const rows = (reviews ?? [])
      .filter((review) => review.kind === group.kind)
      .flatMap((review) =>
        review.items.length > 0 ? review.items.map((item) => ({ review, item: item as Item | null })) : [{ review, item: null }],
      );
    const tools = [...new Set(rows.map(({ review }) => review.tool))].join(", ");
    return { ...group, rows, label: `${group.title} (${tools})` };
  }).filter((group) => group.rows.length > 0);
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
      {reviews && groups.length === 0 && <p className="empty-note">{t.none}</p>}
      {groups.map((group) => (
        <section className={`review-group ${group.kind}`} aria-label={group.label} key={group.kind}>
          <h2>
            {group.label} <span className="review-count">{group.rows.length}</span>
          </h2>
          <table>
            <thead>
              <tr>
                <th>{t.name}</th>
                <th>{t.folder}</th>
                <th className="review-port">{t.portHead}</th>
                <th className="review-state">{t.state}</th>
              </tr>
            </thead>
            <tbody>
              {group.rows.map(({ review, item }) => {
                const name = nameOf(review, item);
                return (
                  <tr data-testid="review" key={`${review.port}:${item?.id ?? ""}`}>
                    <td>
                      <Link to={openPath(review.port, name, item?.path ?? "/")}>{name}</Link>
                    </td>
                    <td className="review-folder" title={review.folder ?? undefined}>
                      {review.folder ? shortFolder(review.folder) : ""}
                    </td>
                    <td className="review-port">{review.port}</td>
                    <td className="review-state">
                      <span className={item?.busy ? "review-busy" : "review-on"}>{item?.busy ? t.compiling : t.on}</span>
                      {item && item.open > 0 && <span className="review-tag">{t.open(item.open)}</span>}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </section>
      ))}
    </div>
  );
}
