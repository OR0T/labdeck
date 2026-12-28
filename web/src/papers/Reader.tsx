import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { api, ApiError, keyed } from "../api";
import { baseName, contentUrl } from "../files/format";
import { InkLayer } from "../ink/layer";
import type { Notes } from "../ink/model";
import { Notebook, type Change } from "../ink/notebook";
import { inkToolbar } from "../ink/toolbar";
import { InkTools } from "../ink/tools";
import PdfPages, { ZoomButtons } from "../pdf/PdfPages";
import { readPref, removePref, writePref } from "../prefs";
import { openPath } from "../reviews/Reviews";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import type { Library } from "./Papers";
import "./papers.css";

const t = strings.papers;
/** A request the browser keeps alive after the page is left may carry at most 64 KB. */
const KEPT_ALIVE = 60_000;
const notesUrl = (path: string) => `/api/papers/notes?path=${encodeURIComponent(path)}`;

function bookOf(path: string) {
  return new Notebook({
    load: () => api.get<Notes>(notesUrl(path)),
    save: (notes, leaving) => api.put<{ rev: number }>(notesUrl(path), notes, leaving && JSON.stringify(notes).length < KEPT_ALIVE),
    keep: (change) => (change ? writePref(`ink-left:${path}`, change) : removePref(`ink-left:${path}`)),
    kept: () => readPref<Change | null>(`ink-left:${path}`, null),
    stale: (error) => error instanceof ApiError && error.code === "stale",
  });
}

/** One PDF of the library, with handwriting kept beside it. */
export default function Reader() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "";
  const navigate = useNavigate();
  const book = useMemo(() => bookOf(path), [path]);
  const tools = useMemo(() => new InkTools(), []);
  const [error, setError] = useState("");
  const [zoom, setZoom] = useState(1);
  const [reader, setReader] = useState<number | null>(null);
  /** Sunlight has this paper already: opening it there sends nothing and starts nothing. */
  const [known, setKnown] = useState(false);
  const [asking, setAsking] = useState(false);
  const [sending, setSending] = useState(false);
  const palette = useRef<HTMLDivElement>(null);
  // `status` and `replaced` are plain values, so a change of either is a new snapshot.
  const state = useSyncExternalStore(
    useCallback((tell) => book.subscribe(tell), [book]),
    () => `${book.status} ${book.replaced}`,
  );
  const [status] = state.split(" ");

  useEffect(() => {
    let over = false;
    book.load().catch((e) => !over && setError(e instanceof ApiError ? e.message : t.cannotOpen));
    api.get<Library>("/api/papers").then(
      (library) => {
        if (over) return;
        setReader(library.reader);
        setKnown(library.papers.some((paper) => paper.path === path && paper.reader_id));
      },
      () => undefined,
    );
    // What is not saved yet goes out when the screen is left or hidden.
    const seen = () => {
      if (document.visibilityState === "hidden") void book.flush(true);
      else void book.back();
    };
    const left = () => void book.flush(true);
    document.addEventListener("visibilitychange", seen);
    window.addEventListener("pagehide", left);
    return () => {
      over = true;
      document.removeEventListener("visibilitychange", seen);
      window.removeEventListener("pagehide", left);
      void book.flush(true);
      book.dispose();
    };
  }, [book, path]);

  useEffect(() => {
    const bar = inkToolbar(tools, book);
    palette.current!.append(bar.element);
    return () => bar.destroy();
  }, [tools, book]);

  const overlay = useCallback(
    (host: HTMLElement, page: number) => {
      const layer = new InkLayer(host, String(page), book, tools);
      return () => layer.destroy();
    },
    [book, tools],
  );

  const send = async () => {
    setSending(true);
    try {
      await book.flush();
      const sent = await api.post<{ port: number; path: string }>(`/api/papers/send?path=${encodeURIComponent(path)}`);
      navigate(openPath(sent.port, "Sunlight", sent.path, "papers"));
    } catch (e) {
      setAsking(false);
      setError(e instanceof ApiError ? e.message : t.cannotOpen);
    } finally {
      setSending(false);
    }
  };

  const notice = error || (book.replaced ? t.stale : "");
  return (
    <div className="reader">
      {/* One row where it fits: on a narrow screen the pen and the zoom go under the name. */}
      <header className="reader-head">
        <Link className="head-btn" to="/papers" aria-label={t.title} title={t.title}>
          ‹
        </Link>
        <h1 className="ellipsis">{baseName(path)}</h1>
        <span className="reader-status" role="status">
          {status === "failed" ? (
            <button className="btn danger" onClick={() => void book.flush()}>
              {t.failed}
            </button>
          ) : status === "saving" ? (
            t.saving
          ) : (
            status === "saved" && t.saved
          )}
        </span>
        {reader && (
          <button className="btn" disabled={sending} onClick={() => (known ? void send() : setAsking(true))}>
            {t.send}
          </button>
        )}
        <div className="reader-tools">
          <div ref={palette} />
          <span className="spacer" />
          <ZoomButtons zoom={zoom} onZoom={setZoom} />
        </div>
      </header>
      {notice && (
        <div className="notice bad" role="alert">
          {notice}
        </div>
      )}
      {status !== "loading" && <PdfPages url={keyed(contentUrl(path))} zoom={zoom} onZoom={setZoom} overlay={overlay} onError={() => setError(t.cannotOpen)} />}
      {asking && (
        <Dialog title={t.sendTitle} onClose={() => !sending && setAsking(false)}>
          <p>{t.sendAsk}</p>
          <div className="actions">
            <button className="btn" disabled={sending} onClick={() => setAsking(false)}>
              {strings.common.cancel}
            </button>
            <button className="btn primary" disabled={sending} onClick={() => void send()}>
              {sending ? t.sending : t.sendYes}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
