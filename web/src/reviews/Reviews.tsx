import { warm } from "./warm";
import { useEffect, useState, useRef } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { strings } from "../strings";
import { shortFolder } from "./address";
import { useSeen } from "../shell/seen";
import { Tool } from "../ui/Tool";
import "../screens/screens.css";
import "./reviews.css";

const t = strings.reviews;
const EVERY_MS = 10_000;
/** How many seconds a tool this screen started is looked for, once a second. */
/** How many seconds a reader or a tool that was just started is looked for. */
export const START_TRIES = 20;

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
        return { review, item, name, mark: group.title, to: openPath(review.port, name, item?.path ?? "/", undefined, group.title, review.owner) };
      })
      // By name, so that a place in the list, and the key that goes to it, stays the same.
      .sort((one, other) => one.name.localeCompare(other.name) || one.review.port - other.review.port),
  );
}

/** Whether the review is the user's own of the tool `name`: another account's, shared, is not what was started. */
const ownOf = (review: Review, name: string) => review.tool === name && !review.owner;

/** Where a review opens inside the app. A page of another account's names its owner, so the window is that page's only. */
export function openPath(port: number, name: string, path: string, from?: "papers", mark?: string, owner?: string): string {
  return `/reviews/open?${new URLSearchParams({ port: String(port), name, path, ...(from ? { from } : {}), ...(mark ? { mark } : {}), ...(owner ? { owner } : {}) })}`;
}

export default function Reviews() {
  const [reviews, setReviews] = useState<Review[] | null>(null);
  const [error, setError] = useState("");
  /** The tools labdeck started for this screen, which are looked for until they are listed. */
  const [started, setStarted] = useState<string[]>([]);
  /** The start could not be asked for. */
  const [startFailed, setStartFailed] = useState(false);
  /** What was started and had not come when the looking ended. */
  const [late, setLate] = useState<string[]>([]);

  // Asked on a timer only while the window shows it, and at once when it does again.
  const seen = useSeen();
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    if (!seen) return;
    again.current();
    const timer = setInterval(() => again.current(), EVERY_MS);
    return () => clearInterval(timer);
  }, [seen]);

  useEffect(() => {
    let over = false;
    let asking = false;
    let starting: string[] = [];
    let seen: Review[] = [];
    let quick: ReturnType<typeof setInterval> | undefined;
    const stopLooking = () => {
      clearInterval(quick);
      quick = undefined;
      if (!over) setStarted([]);
    };
    const ask = () => {
      if (asking || document.visibilityState !== "visible") return;
      asking = true;
      api
        .get<Review[]>("/api/reviews")
        .then(
          (found) => {
            if (over) return;
            warm(listed(found).map(({ review }) => review.port));
            seen = found;
            setReviews(found);
            setError("");
            if (quick && starting.every((name) => found.some((review) => ownOf(review, name)))) stopLooking();
          },
          (e) => {
            if (!over) setError(e instanceof ApiError ? e.message : t.unreachable);
          },
        )
        .finally(() => {
          asking = false;
        });
    };
    again.current = ask;
    ask();
    document.addEventListener("visibilitychange", ask);
    // A tool with a start of its own that does not run is started now, and looked for every second.
    api.post<{ started: string[] }>("/api/reviews/start").then(
      ({ started }) => {
        if (over || started.length === 0) return;
        starting = started;
        setStarted(started);
        let left = START_TRIES;
        quick = setInterval(() => {
          if (--left > 0) return ask();
          stopLooking();
          if (!over) setLate(starting.filter((name) => !seen.some((review) => ownOf(review, name))));
        }, 1000);
      },
      () => {
        if (!over) setStartFailed(true);
      },
    );
    return () => {
      over = true;
      again.current = () => undefined;
      clearInterval(quick);
      document.removeEventListener("visibilitychange", ask);
    };
  }, []);

  const all = listed(reviews ?? []);
  const waiting = started.filter((name) => !(reviews ?? []).some((review) => ownOf(review, name)));
  // One that comes after the looking ended drops out at the next look.
  const stillLate = late.filter((name) => !(reviews ?? []).some((review) => ownOf(review, name)));
  const startError = startFailed ? t.startFailed : stillLate.length > 0 ? t.notStarted(START_TRIES, stillLate.join(", ")) : "";
  const groups = groupsOf(reviews ?? []).map((group) => {
    const rows = all.filter(({ review }) => review.kind === group.kind);
    const tools = [...new Set(rows.map(({ review }) => review.tool))].join(", ");
    return { ...group, rows, label: tools === group.title ? group.title : `${group.title} (${tools})` };
  }).filter((group) => group.rows.length > 0);
  return (
    <Tool title={t.title} className="reviews">
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {startError && (
        <div className="notice bad" role="alert">
          {startError}
        </div>
      )}
      {waiting.length > 0 && (
        <p className="empty-note" role="status">
          {t.starting(waiting.join(", "))}
        </p>
      )}
      {reviews && groups.length === 0 && waiting.length === 0 && <p className="empty-note">{t.none}</p>}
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
    </Tool>
  );
}
