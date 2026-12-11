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
  /** The account whose page it is, when another's shared it with the user. */
  owner?: string;
}

/** The tables of the list, in the order they are shown; the title also goes with each document's name,
 *  as the same paper can be under both. The reader is opened from the papers. */
const GROUPS = [
  { kind: "pages", title: t.pages },
  { kind: "paper", title: t.paper },
];

/** The two tables, then one for each other kind a tool description names, under that tool's title. */
function groupsOf(reviews: Review[]): { kind: string; title: string }[] {
  const others = reviews.filter((review) => review.kind !== "reader" && !GROUPS.some((group) => group.kind === review.kind));
  const kinds = [...new Map(others.map((review) => [review.kind, { kind: review.kind, title: review.title }])).values()];
  return [...GROUPS, ...kinds.sort((one, other) => one.title.localeCompare(other.title))];
}

/** A server with one document is known by its folder; documents of one server by their own names. */
function nameOf(review: Review, item: Item | null): string {
  const folder = review.items.length < 2 ? review.folder?.split("/").filter(Boolean).pop() : undefined;
  return folder ?? item?.name ?? review.title;
}

export interface Listed {
  review: Review;
  item: Item | null;
  name: string;
  /** Which of the groups it is in: HTML, TeX, or the title of another tool. */
  mark: string;
  /** Where it opens inside the app. */
  to: string;
}

/** What is reviewed, in the order it is shown everywhere: pages, then papers, each by name. A server that
 *  told nothing about itself is still one entry, known by its port. The reader is not among them. */
export function listed(reviews: Review[]): Listed[] {
  return groupsOf(reviews).flatMap((group) =>
    reviews
      .filter((review) => review.kind === group.kind)
      .flatMap((review) => (review.items.length > 0 ? review.items.map((item) => item as Item | null) : [null]).map((item) => ({ review, item })))
      .map(({ review, item }) => {
        const name = nameOf(review, item);
        return { review, item, name, mark: group.title, to: openPath(review.port, name, item?.path ?? "/", undefined, group.title) };
      })
      // By name, so that a place in the list, and the key that goes to it, stays the same.
      .sort((one, other) => one.name.localeCompare(other.name) || one.review.port - other.review.port),
  );
}

export function openPath(port: number, name: string, path: string, from?: "papers", mark?: string): string {
  return `/reviews/open?${new URLSearchParams({ port: String(port), name, path, ...(from ? { from } : {}), ...(mark ? { mark } : {}) })}`;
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
            warm(listed(found).map(({ review }) => review.port));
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

  const all = listed(reviews ?? []);
  const groups = groupsOf(reviews ?? []).map((group) => {
    const rows = all.filter(({ review }) => review.kind === group.kind);
    const tools = [...new Set(rows.map(({ review }) => review.tool))].join(", ");
    return { ...group, rows, label: tools === group.title ? group.title : `${group.title} (${tools})` };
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
              {group.rows.map(({ review, item, name, to }) => {
                return (
                  <tr data-testid="review" key={`${review.port}:${item?.id ?? ""}`}>
                    <td>
                      <Link to={to}>{name}</Link>
                    </td>
                    <td className="review-folder" title={review.folder ?? undefined}>
                      {review.folder ? shortFolder(review.folder) : ""}
                    </td>
                    <td className="review-port">{review.port}</td>
                    <td className="review-state">
                      <span className={item?.busy ? "review-busy" : "review-on"}>{item?.busy ? t.compiling : t.on}</span>
                      {item && item.open > 0 && <span className="review-tag">{t.open(item.open)}</span>}
                      {review.owner && <span className="review-tag review-shared">{t.shared(review.owner)}</span>}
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
