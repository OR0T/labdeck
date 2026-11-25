import { useCallback, useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { reviewUrl } from "./address";
import "./reviews.css";

const t = strings.reviews;

/** One review server's own page, shown inside the app. */
export default function ReviewFrame() {
  const [params] = useSearchParams();
  const port = Number(params.get("port"));
  const name = params.get("name") || t.port(port);
  const url = reviewUrl(window.location.hostname, port, params.get("artifact"));
  const [reach, setReach] = useState<"checking" | "yes" | "no">("checking");

  // The server is reached straight from this device, which works only when the device
  // forwards that port too. An answer of any kind means it does.
  const check = useCallback(() => {
    setReach("checking");
    fetch(url, { mode: "no-cors", cache: "no-store" }).then(
      () => setReach("yes"),
      () => setReach("no"),
    );
  }, [url]);
  useEffect(check, [check]);

  const valid = Number.isInteger(port) && port > 0 && port < 65536;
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
      {valid && reach === "yes" && <iframe title={name} src={url} allow="clipboard-read; clipboard-write; fullscreen" />}
      {valid && reach === "no" && (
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
