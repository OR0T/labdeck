import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { isDarkTheme, THEME_CHANGED } from "../theme";
import { api, ApiError } from "../api";
import { framed, letsIn, RELAY_HOST, relays, reviewUrl, toolAddress, type Opened } from "./address";
import { useDesktop } from "../shell/layout";
import { useWide } from "../shell/useWide";
import { ReviewTabs } from "./ReviewTabs";
import { START_TRIES, type Review } from "./Reviews";
import { PinTabs, usePinnedTabs } from "../session/PinTabs";
import type { Library } from "../papers/Papers";
import "./reviews.css";

const t = strings.reviews;

/** labdeck's colour scheme, which the tool's page in the frame follows while it follows the
 *  system's: Safari does not tell a frame the system's (the relay's scheme.js takes it up). */
const scheme = () => (isDarkTheme(document.documentElement.dataset.theme) ? "dark" : "light");

/** One review server's own page, shown inside the app. */
export default function ReviewFrame() {
  const [params] = useSearchParams();
  const windowed = useDesktop();
  const wide = useWide() || windowed;
  const port = Number(params.get("port"));
  const name = params.get("name") || t.port(port);
  const mark = params.get("mark");
  /** The account whose shared page this window is, or null for the user's own. */
  const owner = params.get("owner");
  const path = params.get("path") ?? "/";
  // Opened from the papers screen, the way back leads there.
  const back = params.get("from") === "papers" ? { to: "/papers", label: strings.papers.title } : { to: "/reviews", label: t.title };
  const direct = reviewUrl(window.location.hostname, port, path);
  /** An html-mcp page is framed as embedded; the address for a tab of its own is the page as it is. */
  const embedded = mark === t.pages;
  // The reader is opened from the papers screen, which is also what starts it.
  const reader = params.get("from") === "papers";
  const [reach, setReach] = useState<"checking" | "starting" | "opening" | "yes" | "no" | "failed" | "unlisted" | "tab">("checking");
  const [why, setWhy] = useState("");
  /** What is being started, said while it is looked for. */
  const [starting, setStarting] = useState("");
  /** labdeck has let this address frame the reader, which takes it when it starts again. */
  const [restart, setRestart] = useState(false);
  const frame = useRef<HTMLIFrameElement>(null);
  /** Counts the checks, so an answer for an earlier one is dropped. */
  const round = useRef(0);
  /** What the frame loads first, and the address for a new tab. */
  const [shown, setShown] = useState({ frame: framed(direct, embedded), url: direct });

  // Only a port on the server's list is opened: a link can name any port, and whatever
  // else listens there must not end up in the frame. When the app was opened as
  // this machine itself (localhost, labdeck.localhost), the tool comes through labdeck's own port under a name of its own,
  // and nothing more has to be forwarded. Opened under another name, the tool's own port
  // is used, which has to be forwarded then; an answer of any kind means it is.
  const check = useCallback(() => {
    const mine = ++round.current;
    setReach("checking");
    const straight = () =>
      fetch(direct, { mode: "no-cors", cache: "no-store" }).then(
        () => {
          if (mine !== round.current) return;
          setShown({ frame: framed(direct, embedded), url: direct });
          setReach("yes");
        },
        () => mine === round.current && setReach("no"),
      );
    // The row of this window's own account: a window of the user's own never opens another account's page by port.
    const listed = () => api.get<Review[]>("/api/reviews").then((reviews) => reviews.some((review) => review.port === port && (review.owner ?? null) === owner));
    // Outside, the server starts a tunnel for the tool and is asked until it is up.
    const ask = (left: number) =>
      api.post<Opened>("/api/relay/open", { port }).then(
        (opened) => {
          if (mine !== round.current) return;
          const url = toolAddress(opened, window.location.hostname, window.location.port, path);
          if (url === "wait" && left > 0) {
            setReach("opening");
            setTimeout(() => mine === round.current && ask(left - 1), 1500);
          } else if (url && url !== "wait") {
            setShown({ frame: framed(url, embedded), url });
            setReach("yes");
          } else {
            void straight();
          }
        },
        (error) => {
          if (mine !== round.current) return;
          if (error instanceof ApiError && error.status === 409) {
            setWhy(error.message);
            setReach("failed");
          } else {
            void straight();
          }
        },
      );
    const none = () => mine === round.current && setReach("unlisted");
    // A reader that signs a browser in only through an address made for once goes into a frame
    // only where its pages say this one may hold them (Sunlight's frame_ancestors): the relay
    // signs it in there. Anywhere else it is opened in a tab of its own.
    const open = () =>
      api.post<{ url: string; frames?: string[]; after_restart?: string[] }>("/api/papers/reader/launch", { port, path }).then(
        ({ frames, after_restart }) => {
          if (mine !== round.current) return;
          if (letsIn(frames, window.location.origin)) void ask(80);
          else {
            setRestart(letsIn(after_restart, window.location.origin));
            setReach("tab");
          }
        },
        (error) => {
          if (mine !== round.current) return;
          // Review servers and readers opened as they are.
          if (error instanceof ApiError && (error.code === "no_launch" || error.code === "no_reader")) void ask(80);
          else {
            setWhy(error instanceof ApiError ? error.message : t.launchFailed);
            setReach("failed");
          }
        },
      );
    // The reader is started by the papers screen, and other tools by the Pages screen. A window
    // of either that was kept comes back without that screen, so it starts its program itself
    // and looks until it listens.
    const look = (left: number, reading: boolean) =>
      setTimeout(() => {
        if (mine !== round.current) return;
        listed().then((there) => {
          if (mine !== round.current) return;
          if (there) return void open();
          const next = () => (left > 1 ? look(left - 1, reading) : none());
          if (!reading) return next();
          // labdeck may install or update Sunlight before it starts it: that is waited for as
          // long as it goes on, and a failed install says why.
          api.get<Library>("/api/papers").then((library) => {
            if (mine !== round.current) return;
            if (library.setup_error) {
              setWhy(strings.papers.installFailed(library.setup_error));
              setReach("failed");
            } else if (library.preparing) look(left, reading);
            else next();
          }, none);
        }, none);
      }, 1000);
    listed().then((there) => {
      if (mine !== round.current) return;
      if (there) return void open();
      if (reader) {
        setStarting(strings.papers.starting);
        setReach("starting");
        return void api.post("/api/papers/reader/start").then(() => mine === round.current && look(START_TRIES, true), none);
      }
      // Only the tool of the window's own group is started: a stale TeX or HTML window starts nothing.
      // Another account's page that is gone is not the user's to start.
      if (!mark || owner) return none();
      api.post<{ started: string[] }>("/api/reviews/start", { title: mark }).then(({ started }) => {
        if (mine !== round.current) return;
        if (started.length === 0) return none();
        setStarting(t.starting(started.join(", ")));
        setReach("starting");
        look(START_TRIES, false);
      }, none);
    }, none);
  }, [direct, mark, owner, path, port, reader]);
  useEffect(() => {
    check();
    return () => void round.current++;
  }, [check]);

  // The frame's name says the scheme its first page starts with. A page loaded in it later, and
  // every change, is told the scheme as it is then: a frame keeps the name it was given first.
  const tell = useCallback(() => {
    const target = frame.current;
    target?.contentWindow?.postMessage({ type: "labdeck-scheme", dark: scheme() === "dark" }, new URL(target.src, location.href).origin);
  }, []);
  useEffect(() => {
    window.addEventListener(THEME_CHANGED, tell);
    return () => window.removeEventListener(THEME_CHANGED, tell);
  }, [tell]);

  const valid = reach !== "unlisted" && reach !== "tab";
  // Made at the press: an address is good once and for two minutes. The tab is opened at once,
  // while the press still counts, and sent on when the address comes.
  const [tabError, setTabError] = useState(false);
  const openTab = () => {
    const tab = window.open("", "_blank");
    setTabError(false);
    api.post<{ url: string }>("/api/papers/reader/launch", { port, path }).then(
      ({ url }) => {
        if (!tab) return void window.open(url, "_blank", "noopener");
        tab.opener = null;
        tab.location.replace(url);
      },
      () => {
        tab?.close();
        setTabError(true);
      },
    );
  };
  // A wide screen and a window have the documents of the same tool as tabs. The reader, opened from the papers, has none.
  const tabbed = wide && params.get("from") !== "papers";
  // Pinned, the tabs stay down above the document instead of waiting as an edge.
  const [pinned, togglePinned] = usePinnedTabs("review");
  return (
    <div className={tabbed && !pinned ? "review-frame tabs-by-edge" : "review-frame"}>
      {tabbed ? (
        <ReviewTabs port={port} path={path} mark={mark}>
          <PinTabs pinned={pinned} toggle={togglePinned} />
          {valid && (
            <a className="head-btn" href={shown.url} target="_blank" rel="noreferrer" aria-label={t.newTab} title={t.newTab}>
              ↗
            </a>
          )}
        </ReviewTabs>
      ) : (
        <header className="review-head">
          <Link className="head-btn" to={back.to} aria-label={back.label} title={back.label}>
            ‹
          </Link>
          <h1 className="ellipsis">
            {name} {mark && <span className="review-mark">{mark}</span>}
          </h1>
          {valid && (
            <a className="head-btn" href={shown.url} target="_blank" rel="noreferrer" aria-label={t.newTab} title={t.newTab}>
              ↗
            </a>
          )}
        </header>
      )}
      {/* The frame says it is the app's (its origin alone, where the app sends no referrer): the relay tells a tool with a sign-in so. */}
      {reach === "yes" && <iframe ref={frame} name={`labdeck-${scheme()}`} onLoad={tell} title={name} src={shown.frame} referrerPolicy="origin" allow="clipboard-read; clipboard-write; fullscreen" />}
      {reach === "tab" && (
        <div className="review-hint" role="status">
          <p>{t.ownTab(name)}</p>
          <button className="btn primary" onClick={openTab}>
            {t.openTab(name)}
          </button>
          <p>{tabError ? t.launchFailed : t.tabForward(port)}</p>
          <code>
            ssh -L {port}:127.0.0.1:{port} …
          </code>
          {(restart || relays(window.location.hostname)) &&
            (restart ? (
              <>
                <p>{t.frameRestart}</p>
                <code>sunlight restart</code>
              </>
            ) : (
              <>
                <p>{t.frameHint}</p>
                <code>frame_ancestors={window.location.origin}</code>
              </>
            ))}
        </div>
      )}
      {reach === "starting" && (
        <div className="review-hint" role="status">
          <p>{starting}</p>
        </div>
      )}
      {reach === "opening" && (
        <div className="review-hint" role="status">
          <p>{t.opening}</p>
        </div>
      )}
      {reach === "failed" && (
        <div className="review-hint" role="alert">
          <p>{why}</p>
          <button className="btn primary" onClick={check}>
            {t.again}
          </button>
        </div>
      )}
      {reach === "unlisted" && (
        <div className="review-hint" role="alert">
          <p>{t.unlisted}</p>
          {port > 0 && (
            <button className="btn primary" onClick={check}>
              {t.again}
            </button>
          )}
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
