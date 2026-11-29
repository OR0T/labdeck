import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { AssistantItem } from "../session/items/AssistantItem";
import { strings } from "../strings";
import { baseName, contentUrl, fileSize, folderOf, folderUrl, viewAs } from "./format";
import "../session/conversation.css";
import "./files.css";

const PdfPages = lazy(() => import("../pdf/PdfPages"));
const ZoomButtons = lazy(() => import("../pdf/PdfPages").then((m) => ({ default: m.ZoomButtons })));

const t = strings.files;
/** How much of a text file is fetched at a time, from its end backwards. */
const PIECE = 256 * 1024;
/** Markdown larger than this is shown as text. */
const MARKDOWN_LIMIT = 2 * 1024 * 1024;

interface Text {
  /** Offset of the first byte shown. */
  start: number;
  total: number;
  text: string;
}

type Loaded = { kind: "text"; data: Text } | { kind: "binary" } | { kind: "error"; message: string };

/** Bytes `first`…`last` of a text file, cut so it begins at the start of a line. */
async function piece(path: string, range: string): Promise<Loaded> {
  let response: Response;
  try {
    response = await fetch(contentUrl(path), { headers: { range }, credentials: "same-origin" });
  } catch {
    return { kind: "error", message: t.unreachable };
  }
  if (!response.ok) {
    let message = t.cannotRead;
    try {
      message = (await response.json()).message ?? message;
    } catch {
      // not a JSON body
    }
    return { kind: "error", message };
  }
  if (!(response.headers.get("content-type") ?? "").startsWith("text/plain")) {
    await response.body?.cancel();
    return { kind: "binary" };
  }
  let bytes = new Uint8Array(await response.arrayBuffer());
  // "bytes 100-199/1000"; absent when the whole (or an empty) file came back.
  const match = /bytes (\d+)-\d+\/(\d+)/.exec(response.headers.get("content-range") ?? "");
  let start = match ? Number(match[1]) : 0;
  const total = match ? Number(match[2]) : bytes.length;
  if (start > 0) {
    // The piece begins somewhere inside a line, possibly inside a character.
    const newline = bytes.indexOf(10);
    if (newline >= 0 && newline < bytes.length - 1) {
      bytes = bytes.subarray(newline + 1);
      start += newline + 1;
    }
  }
  return { kind: "text", data: { start, total, text: new TextDecoder().decode(bytes) } };
}

function TextView({ path, markdown }: { path: string; markdown: boolean }) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [wrap, setWrap] = useState(true);
  const [source, setSource] = useState(false);
  const box = useRef<HTMLPreElement>(null);
  // Where the view should be after the next render: at the end, or where it was before text was added above.
  const keep = useRef<"end" | number | null>("end");

  const load = useCallback(() => {
    keep.current = "end";
    piece(path, `bytes=-${markdown ? MARKDOWN_LIMIT : PIECE}`).then(setLoaded);
  }, [path, markdown]);
  useEffect(load, [load]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el || keep.current === null) return;
    el.scrollTop = keep.current === "end" ? el.scrollHeight : el.scrollHeight - keep.current;
    keep.current = null;
  }, [loaded, wrap, source]);

  async function earlier() {
    if (loaded?.kind !== "text") return;
    const { start, total, text } = loaded.data;
    const more = await piece(path, `bytes=${Math.max(0, start - PIECE)}-${start - 1}`);
    if (more.kind !== "text") return setLoaded(more);
    if (box.current) keep.current = box.current.scrollHeight - box.current.scrollTop;
    setLoaded({ kind: "text", data: { start: more.data.start, total, text: more.data.text + text } });
  }

  if (!loaded) return <p className="empty-note">{strings.loading}</p>;
  if (loaded.kind === "error")
    return (
      <div className="notice bad" role="alert">
        {loaded.message}
      </div>
    );
  if (loaded.kind === "binary")
    return (
      <div className="empty-state">
        <p>{t.cannotShow}</p>
      </div>
    );
  const { start, total, text } = loaded.data;
  const drawn = markdown && start === 0 && !source;
  return (
    <>
      <div className="fileview-tools">
        <span className="num meta">{fileSize(total)}</span>
        {start > 0 && (
          <button className="btn" onClick={earlier}>
            {t.earlier}
          </button>
        )}
        <span className="spacer" />
        {markdown && start === 0 && (
          <button className="btn" aria-pressed={source} onClick={() => setSource(!source)}>
            {t.source}
          </button>
        )}
        {!drawn && (
          <button className="btn" aria-pressed={wrap} onClick={() => setWrap(!wrap)}>
            {t.wrap}
          </button>
        )}
        <button className="btn" onClick={load}>
          {t.refresh}
        </button>
      </div>
      {drawn ? (
        <div className="fileview-md">
          <AssistantItem text={text} />
        </div>
      ) : (
        <pre ref={box} className={`fileview-text num${wrap ? " wrap" : ""}`} data-testid="file-text" tabIndex={0}>
          {text}
        </pre>
      )}
    </>
  );
}

export default function FileView() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "/";
  const name = baseName(path);
  const kind = viewAs(name);
  const [actual, setActual] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [broken, setBroken] = useState(false);
  const url = contentUrl(path);

  return (
    <div className="fileview">
      <header className="fileview-head">
        <Link className="head-btn" to={folderUrl(folderOf(path))} aria-label={t.toFolder}>
          ‹
        </Link>
        <h1 className="ellipsis">{name}</h1>
        {kind === "pdf" && (
          <Suspense fallback={null}>
            <ZoomButtons zoom={zoom} onZoom={setZoom} />
          </Suspense>
        )}
        {kind === "pdf" && (
          <a className="btn" href={url} target="_blank" rel="noopener noreferrer">
            {t.newTab}
          </a>
        )}
        <a className="btn" href={contentUrl(path, true)}>
          {t.download}
        </a>
      </header>
      {kind === "image" && (
        <div className={`fileview-image${actual ? " actual" : ""}`} onClick={() => setActual(!actual)}>
          <img src={url} alt={name} />
        </div>
      )}
      {kind === "pdf" && (
        <Suspense fallback={null}>
          <PdfPages url={url} zoom={zoom} onZoom={setZoom} onError={() => setBroken(true)} />
        </Suspense>
      )}
      {broken && (
        <div className="notice bad" role="alert">
          {strings.papers.cannotOpen}
        </div>
      )}
      {kind === "video" && <video className="fileview-media" src={url} controls playsInline />}
      {kind === "audio" && <audio className="fileview-audio" src={url} controls />}
      {(kind === "text" || kind === "markdown") && <TextView key={path} path={path} markdown={kind === "markdown"} />}
    </div>
  );
}
