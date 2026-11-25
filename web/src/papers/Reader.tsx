import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.mjs?url";
import { api, ApiError } from "../api";
import { baseName, contentUrl } from "../files/format";
import { readPref, writePref } from "../prefs";
import { openPath } from "../reviews/Reviews";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { drawScale, hit, pathOf, writes, type Notes, type Stroke, type Tool } from "./ink";
import type { Library } from "./Papers";
import "./papers.css";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

const t = strings.papers;
/** The page's width in the units strokes are drawn in. */
const UNITS = 1000;
const COLOURS: Record<Stroke["tool"], string[]> = {
  pen: ["#1c1c1c", "#d1343b", "#1f5fd1"],
  marker: ["#ffd400", "#ff7a90", "#5cc8ff"],
};
const WIDTH: Record<Stroke["tool"], number> = { pen: 0.0025, marker: 0.018 };
const ERASER_REACH = 0.012;
const SAVE_AFTER_MS = 1000;
const ZOOMS = [1, 1.5, 2, 3];
/** A4 until the page itself says. */
const USUAL_ASPECT = 1.414;
/** A request the browser keeps alive after the page is left may carry at most 64 KB. */
const KEPT_ALIVE = 60_000;

type Doc = Awaited<ReturnType<typeof pdfjs.getDocument>["promise"]>;
type Status = "saved" | "saving" | "failed";
const notesUrl = (path: string) => `/api/papers/notes?path=${encodeURIComponent(path)}`;

interface PageProps {
  doc: Doc;
  number: number;
  strokes: Stroke[];
  tool: Tool;
  colour: number;
  finger: boolean;
  onChange: (page: number, next: Stroke[]) => void;
}

function PageView({ doc, number, strokes, tool, colour, finger, onChange }: PageProps) {
  const holder = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const live = useRef<SVGPathElement>(null);
  const [near, setNear] = useState(false);
  const [aspect, setAspect] = useState(USUAL_ASPECT);
  const [width, setWidth] = useState(0);
  const drawing = useRef<{ pointer: number; points: number[] } | null>(null);
  const latest = useRef(strokes);
  latest.current = strokes;

  useEffect(() => {
    const element = holder.current!;
    const seen = new IntersectionObserver((entries) => setNear(entries.some((entry) => entry.isIntersecting)), { rootMargin: "600px 0px" });
    const sized = new ResizeObserver(() => setWidth(Math.round(element.clientWidth)));
    seen.observe(element);
    sized.observe(element);
    return () => {
      seen.disconnect();
      sized.disconnect();
    };
  }, []);

  // The page is drawn when it comes near the screen, and again when its size changes.
  // Far from the screen it gives its bitmap back: a long paper would otherwise hold more
  // canvas memory than a phone or tablet allows.
  useEffect(() => {
    if (!near) {
      const target = canvas.current!;
      target.width = 0;
      target.height = 0;
      target.removeAttribute("data-drawn");
      return;
    }
    if (width === 0) return;
    let over = false;
    let task: { cancel: () => void; promise: Promise<unknown> } | null = null;
    doc.getPage(number).then((page) => {
      if (over) return;
      const base = page.getViewport({ scale: 1 });
      setAspect(base.height / base.width);
      const scale = drawScale(width, window.devicePixelRatio, base.width, base.height);
      const viewport = page.getViewport({ scale });
      const target = canvas.current!;
      target.width = Math.round(viewport.width);
      target.height = Math.round(viewport.height);
      task = page.render({ canvasContext: target.getContext("2d")!, viewport });
      task.promise.then(
        () => {
          if (!over) target.setAttribute("data-drawn", "true");
          page.cleanup();
        },
        () => undefined, // cancelled by a newer drawing
      );
    });
    return () => {
      over = true;
      task?.cancel();
    };
  }, [doc, number, near, width]);

  // A Pencil is a touch to Safari and would scroll the page; stopping the touch here
  // leaves the pointer events that draw. A finger keeps scrolling unless it writes too.
  useEffect(() => {
    const element = holder.current!;
    const stop = (event: TouchEvent) => {
      if (tool === "hand") return;
      const stylus = Array.from(event.touches).some((touch) => (touch as Touch & { touchType?: string }).touchType === "stylus");
      if (finger || stylus) event.preventDefault();
    };
    element.addEventListener("touchstart", stop, { passive: false });
    element.addEventListener("touchmove", stop, { passive: false });
    return () => {
      element.removeEventListener("touchstart", stop);
      element.removeEventListener("touchmove", stop);
    };
  }, [tool, finger]);

  const where = (event: { clientX: number; clientY: number }): [number, number] => {
    const box = holder.current!.getBoundingClientRect();
    return [(event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height];
  };
  const erase = (x: number, y: number) => {
    const left = latest.current.filter((stroke) => !hit(stroke, x, y, ERASER_REACH, aspect));
    if (left.length !== latest.current.length) onChange(number, left);
  };
  const down = (event: ReactPointerEvent) => {
    // A second pointer (a palm, another finger) does not take over the stroke being written.
    if (drawing.current || !writes(event.pointerType, tool, finger) || (event.pointerType === "mouse" && event.button !== 0)) return;
    event.preventDefault();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // not a pointer that can be captured
    }
    const [x, y] = where(event);
    drawing.current = { pointer: event.pointerId, points: [x, y] };
    if (tool === "eraser") erase(x, y);
    else live.current?.setAttribute("d", pathOf([x, y], UNITS, UNITS * aspect));
  };
  const move = (event: ReactPointerEvent) => {
    const now = drawing.current;
    if (!now || now.pointer !== event.pointerId) return;
    const events = event.nativeEvent.getCoalescedEvents?.() ?? [];
    for (const one of events.length > 0 ? events : [event.nativeEvent]) {
      const [x, y] = where(one);
      if (tool === "eraser") erase(x, y);
      else now.points.push(x, y);
    }
    if (tool !== "eraser") live.current?.setAttribute("d", pathOf(now.points, UNITS, UNITS * aspect));
  };
  const up = (event: ReactPointerEvent) => {
    const now = drawing.current;
    if (!now || now.pointer !== event.pointerId) return;
    drawing.current = null;
    live.current?.setAttribute("d", "");
    if (tool === "pen" || tool === "marker") {
      const points = now.points.map((value) => Math.round(value * 1e5) / 1e5);
      onChange(number, [...latest.current, { tool, colour: COLOURS[tool][colour], width: WIDTH[tool], points }]);
    }
  };

  // What the system takes away mid-stroke (palm rejection, a gesture) leaves no mark.
  const cancel = (event: ReactPointerEvent) => {
    if (drawing.current?.pointer !== event.pointerId) return;
    drawing.current = null;
    live.current?.setAttribute("d", "");
  };

  const height = UNITS * aspect;
  const kind = tool === "pen" || tool === "marker" ? tool : "pen";
  return (
    <div
      className={`reader-page${tool === "hand" ? "" : " writing"}${finger ? " finger" : ""}`}
      data-testid="page"
      ref={holder}
      style={{ aspectRatio: `1 / ${aspect}` }}
      aria-label={t.page(number)}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={cancel}
    >
      <canvas ref={canvas} />
      <svg viewBox={`0 0 ${UNITS} ${height}`} preserveAspectRatio="none" aria-hidden="true">
        {strokes.map((stroke, n) => (
          <path key={n} className={stroke.tool} d={pathOf(stroke.points, UNITS, height)} stroke={stroke.colour} strokeWidth={stroke.width * UNITS} />
        ))}
        <path ref={live} className={kind} stroke={COLOURS[kind][colour]} strokeWidth={WIDTH[kind] * UNITS} />
      </svg>
    </div>
  );
}

/** One PDF of the library, with handwriting kept beside it. */
export default function Reader() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "";
  const navigate = useNavigate();
  const [doc, setDoc] = useState<Doc | null>(null);
  const [error, setError] = useState("");
  const [pages, setPages] = useState<Notes["pages"]>({});
  const [loaded, setLoaded] = useState(false);
  const [tool, setTool] = useState<Tool>("hand");
  const [colour, setColour] = useState(0);
  const [finger, setFinger] = useState(() => readPref("papers-finger", false));
  const [zoom, setZoom] = useState(0);
  const [status, setStatus] = useState<Status>("saved");
  const [notice, setNotice] = useState("");
  const [canUndo, setCanUndo] = useState(false);
  const [reader, setReader] = useState<number | null>(null);
  const [asking, setAsking] = useState(false);
  const [sending, setSending] = useState(false);

  const rev = useRef(0);
  const current = useRef(pages);
  current.current = pages;
  const dirty = useRef(false);
  const saving = useRef(false);
  const leaving = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const undone = useRef<{ page: number; before: Stroke[] }[]>([]);

  useEffect(() => {
    let over = false;
    const task = pdfjs.getDocument({ url: contentUrl(path), isEvalSupported: false });
    task.promise.then(
      (opened) => !over && setDoc(opened),
      () => !over && setError(t.cannotOpen),
    );
    api.get<Notes>(notesUrl(path)).then(
      (notes) => {
        if (over) return;
        rev.current = notes.rev;
        setPages(notes.pages);
        setLoaded(true);
      },
      (e) => !over && setError(e instanceof ApiError ? e.message : t.cannotOpen),
    );
    api.get<Library>("/api/papers").then(
      (library) => !over && setReader(library.reader),
      () => undefined,
    );
    return () => {
      over = true;
      void task.destroy();
    };
  }, [path]);

  const save = useCallback(async (leavingNow = false) => {
    clearTimeout(timer.current);
    if (leavingNow) leaving.current = true;
    if (saving.current || !dirty.current) return;
    saving.current = true;
    dirty.current = false;
    setStatus("saving");
    try {
      const notes = { version: 1, rev: rev.current, pages: current.current };
      const kept = leaving.current && JSON.stringify(notes).length < KEPT_ALIVE;
      const stored = await api.put<{ rev: number }>(notesUrl(path), notes, kept);
      rev.current = stored.rev;
      setStatus(dirty.current ? "saving" : "saved");
    } catch (e) {
      if (e instanceof ApiError && e.code === "stale") {
        // Another device wrote first. Its notes win; what was drawn here since is dropped.
        try {
          const notes = await api.get<Notes>(notesUrl(path));
          rev.current = notes.rev;
          undone.current = [];
          setCanUndo(false);
          setPages(notes.pages);
          // What was drawn meanwhile went with the old pages; there is nothing to save again.
          dirty.current = false;
          setStatus("saved");
          setNotice(t.stale);
        } catch {
          dirty.current = true;
          setStatus("failed");
        }
      } else {
        dirty.current = true;
        setStatus("failed");
        saving.current = false;
        return;
      }
    }
    saving.current = false;
    // Strokes that came while this save was out: at once when leaving, since a hidden
    // page's timers may never run.
    if (dirty.current) {
      if (leaving.current) void save();
      else timer.current = setTimeout(() => void save(), SAVE_AFTER_MS);
    }
  }, [path]);

  // What is not saved yet goes out when the screen is left or hidden.
  useEffect(() => {
    const seen = () => {
      if (document.visibilityState === "hidden") void save(true);
      else leaving.current = false;
    };
    const left = () => void save(true);
    document.addEventListener("visibilitychange", seen);
    window.addEventListener("pagehide", left);
    return () => {
      document.removeEventListener("visibilitychange", seen);
      window.removeEventListener("pagehide", left);
      void save(true);
    };
  }, [save]);

  const changed = (next: Notes["pages"]) => {
    setPages(next);
    current.current = next;
    dirty.current = true;
    // Not on disk until the save a moment later has answered.
    setStatus("saving");
    setNotice("");
    leaving.current = false;
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void save(), SAVE_AFTER_MS);
  };
  const withPage = (page: number, strokes: Stroke[]) => {
    const next = { ...current.current };
    if (strokes.length > 0) next[page] = strokes;
    else delete next[page];
    return next;
  };
  const change = useCallback((page: number, strokes: Stroke[]) => {
    undone.current.push({ page, before: current.current[page] ?? [] });
    setCanUndo(true);
    changed(withPage(page, strokes));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [save]);
  const undo = () => {
    const last = undone.current.pop();
    if (!last) return;
    setCanUndo(undone.current.length > 0);
    changed(withPage(last.page, last.before));
  };

  const send = async () => {
    setSending(true);
    try {
      await save();
      const sent = await api.post<{ port: number; path: string }>(`/api/papers/send?path=${encodeURIComponent(path)}`);
      navigate(openPath(sent.port, "Sunlight", sent.path));
    } catch (e) {
      setAsking(false);
      setNotice(e instanceof ApiError ? e.message : t.cannotOpen);
    } finally {
      setSending(false);
    }
  };

  const tools: [Tool, string][] = [["hand", t.hand], ["pen", t.pen], ["marker", t.marker], ["eraser", t.eraser]];
  const palette = COLOURS[tool === "marker" ? "marker" : "pen"];
  return (
    <div className="reader">
      <header className="reader-head">
        <Link className="btn" to="/papers">
          {t.title}
        </Link>
        <h1 className="ellipsis">{baseName(path)}</h1>
        <span className="reader-status" role="status">
          {status === "failed" ? (
            <button className="btn danger" onClick={() => void save()}>
              {t.failed}
            </button>
          ) : status === "saving" ? (
            t.saving
          ) : (
            loaded && t.saved
          )}
        </span>
        {reader && (
          <button className="btn" onClick={() => setAsking(true)}>
            {t.send}
          </button>
        )}
      </header>
      <div className="reader-tools" role="toolbar" aria-label={t.tools}>
        {tools.map(([name, label]) => (
          <button className="btn" key={name} aria-pressed={tool === name} onClick={() => setTool(name)}>
            {label}
          </button>
        ))}
        <span className="reader-colours" role="group" aria-label={t.colours}>
          {palette.map((value, n) => (
            <button key={value} className="swatch" style={{ background: value }} aria-label={t.colour(n + 1)} aria-pressed={colour === n} onClick={() => setColour(n)} />
          ))}
        </span>
        <button className="btn" disabled={!canUndo} onClick={undo}>
          {t.undo}
        </button>
        <button
          className="btn"
          aria-pressed={finger}
          onClick={() => {
            writePref("papers-finger", !finger);
            setFinger(!finger);
          }}
        >
          {t.finger}
        </button>
        <span className="spacer" />
        <button className="btn icon" aria-label={t.smaller} disabled={zoom === 0} onClick={() => setZoom(zoom - 1)}>
          −
        </button>
        <span className="num">{Math.round(ZOOMS[zoom] * 100)}%</span>
        <button className="btn icon" aria-label={t.larger} disabled={zoom === ZOOMS.length - 1} onClick={() => setZoom(zoom + 1)}>
          +
        </button>
      </div>
      {(error || notice) && (
        <div className="notice bad" role="alert">
          {error || notice}
        </div>
      )}
      <div className="reader-pages">
        <div className="reader-sheet" style={{ width: `${ZOOMS[zoom] * 100}%` }}>
          {doc &&
            loaded &&
            Array.from({ length: doc.numPages }, (_, n) => (
              <PageView key={n + 1} doc={doc} number={n + 1} strokes={pages[n + 1] ?? []} tool={tool} colour={colour} finger={finger} onChange={change} />
            ))}
        </div>
      </div>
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
