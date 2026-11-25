import { useCallback, useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { api } from "../api";
import { reviewUrl } from "./address";
import "./reviews.css";

const t = strings.reviews;

/** One review server's own page, shown inside the app. */
export default function ReviewFrame() {
  const [params] = useSearchParams();
  const port = Number(params.get("port"));
  const name = params.get("name") || t.port(port);
  const url = reviewUrl(window.location.hostname, port, params.get("path") ?? "/");
  const [reach, setReach] = useState<"checking" | "yes" | "no" | "unlisted">("checking");

  // Only a port on the server's list is opened: a link can name any port, and whatever
  // else listens there must not end up in the frame. The review server itself is reached
  // straight from this device, which works only when the device forwards that port too;
  // an answer of any kind means it does.
  const check = useCallback(() => {
    setReach("checking");
    api.get<{ port: number }[]>("/api/reviews").then(
      (listed) => {
        if (!listed.some((review) => review.port === port)) return setReach("unlisted");
        fetch(url, { mode: "no-cors", cache: "no-store" }).then(
          () => setReach("yes"),
          () => setReach("no"),
        );
      },
      () => setReach("unlisted"),
    );
  }, [url, port]);
  useEffect(check, [check]);

  const valid = reach !== "unlisted";
  return (
    <div className="review-frame">
      <header className="review-head">
        <Link className="btn" to="/reviews">
          {t.title}
        </Link>
        <h1 className="ellipsis">{name}</h1>
        {valid && (
          <a className="btn" href={url} target="_blank" rel="noreferrer">
            {t.newTab}
          </a>
        )}
      </header>
      {reach === "yes" && <iframe title={name} src={url} allow="clipboard-read; clipboard-write; fullscreen" />}
      {reach === "unlisted" && (
        <div className="review-hint" role="alert">
          <p>{t.unlisted}</p>
        </div>
      )}
      {reach === "no" && (
        <div className="review-hint" role="alert">
          <p>{t.forward(port)}</p>
          <code>
            ssh -L {port}:localhost:{port} …
          </code>
          <button className="btn primary" onClick={check}>
            {t.again}
          </button>
        </div>
      )}
    </div>
  );
}
