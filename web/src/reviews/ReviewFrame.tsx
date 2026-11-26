import { useCallback, useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { api } from "../api";
import { RELAY_HOST, relayBase, relays, reviewUrl } from "./address";
import "./reviews.css";

const t = strings.reviews;

/** One review server's own page, shown inside the app. */
export default function ReviewFrame() {
  const [params] = useSearchParams();
  const port = Number(params.get("port"));
  const name = params.get("name") || t.port(port);
  const path = params.get("path") ?? "/";
  // Opened from the papers screen, the way back leads there.
  const back = params.get("from") === "papers" ? { to: "/papers", label: strings.papers.title } : { to: "/reviews", label: t.title };
  const direct = reviewUrl(window.location.hostname, port, path);
  const [reach, setReach] = useState<"checking" | "yes" | "no" | "unlisted">("checking");
  /** What the frame loads first, and the address for a new tab. */
  const [shown, setShown] = useState({ frame: direct, url: direct });

  // Only a port on the server's list is opened: a link can name any port, and whatever
  // else listens there must not end up in the frame. When the app was opened as
  // this machine itself (localhost, labdeck.localhost), the tool comes through labdeck's own port under a name of its own,
  // and nothing more has to be forwarded. Opened under another name, the tool's own port
  // is used, which has to be forwarded then; an answer of any kind means it is.
  const check = useCallback(() => {
    setReach("checking");
    const straight = () =>
      fetch(direct, { mode: "no-cors", cache: "no-store" }).then(
        () => {
          setShown({ frame: direct, url: direct });
          setReach("yes");
        },
        () => setReach("no"),
      );
    api.get<{ port: number }[]>("/api/reviews").then(
      (listed) => {
        if (!listed.some((review) => review.port === port)) return setReach("unlisted");
        if (!relays(window.location.hostname)) return void straight();
        api.post<{ name: string }>("/api/relay/open", { port }).then(({ name }) => {
          const url = `${relayBase(name, window.location.port)}${path.startsWith("/") ? path : "/"}`;
          setShown({ frame: url, url });
          setReach("yes");
        }, straight);
      },
      () => setReach("unlisted"),
    );
  }, [direct, path, port]);
  useEffect(check, [check]);

  const valid = reach !== "unlisted";
  return (
    <div className="review-frame">
      <header className="review-head">
        <Link className="btn" to={back.to}>
          {back.label}
        </Link>
        <h1 className="ellipsis">{name}</h1>
        {valid && (
          <a className="btn" href={shown.url} target="_blank" rel="noreferrer">
            {t.newTab}
          </a>
        )}
      </header>
      {reach === "yes" && <iframe title={name} src={shown.frame} allow="clipboard-read; clipboard-write; fullscreen" />}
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
          <p>
            {t.orOnePort}{" "}
            <a href={`http://${RELAY_HOST}:${window.location.port}/reviews`}>
              http://{RELAY_HOST}:{window.location.port}
            </a>
          </p>
          <button className="btn primary" onClick={check}>
            {t.again}
          </button>
        </div>
      )}
    </div>
  );
}
