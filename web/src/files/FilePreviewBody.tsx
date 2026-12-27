import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { keyed, withKey } from "../api";
import { strings } from "../strings";
import { baseName, contentUrl, extensionOf, fileSize, viewAs, type ViewKind } from "./format";
import { isHighlightable, parseCsv, tokenizeCode } from "./preview";
import { putAway } from "../shell/seen";
import { later } from "../later";
import "../session/conversation.css";

const loading = () => <p className="empty-note">{strings.loading}</p>;
const PdfPages = later(() => import("../pdf/PdfPages"), loading);
const TextFile = later(() => import("./text/TextFile"), loading);
const GdsView = later(() => import("./gds/GdsView"), loading);
const OfficeView = later(() => import("./office/OfficeView"), loading);
const ArchiveView = later(() => import("./previews/ArchiveView"), loading);
const NpyView = later(() => import("./previews/NpyView"), loading);
export const ZoomButtons = later(async () => ({ default: (await import("../pdf/PdfPages")).ZoomButtons }));

const t = strings.files;
const PIECE = 256 * 1024;
const RICH_LIMIT = 2 * 1024 * 1024;
export const EDIT_LIMIT = 2 * 1024 * 1024;
const HIGHLIGHT_LIMIT = 250 * 1024;

const MD_PLUGINS = [remarkGfm];

const SAFE_MD_COMPONENTS: Components = {
  a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noopener noreferrer" />,
  // Never fire network requests to external servers, other localhost ports, or /api/* from untrusted Markdown files.
  img: ({ node: _node, src, alt }) => {
    if (typeof src === "string" && /^data:image\/(?:png|jpe?g|gif|webp);base64,/i.test(src)) {
      return <img src={src} alt={alt ?? ""} />;
    }
    return <span className="md-img-blocked">{alt ? `[${alt}]` : "[image]"}</span>;
  },
  table: ({ node: _node, ...props }) => (
    <div className="md-table">
      <table {...props} />
    </div>
  ),
};

const HTML_PREVIEW_CSP =
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;">`;

/** Injects a strict CSP meta tag into untrusted HTML preview content so sandboxed iframes make zero network requests. */
export function sandboxHtml(raw: string): string {
  if (/<head[\s>]/i.test(raw)) {
    return raw.replace(/<head([^>]*)>/i, `<head$1>${HTML_PREVIEW_CSP}`);
  }
  if (/<html[\s>]/i.test(raw)) {
    return raw.replace(/<html([^>]*)>/i, `<html$1><head>${HTML_PREVIEW_CSP}</head>`);
  }
  if (/^\s*<!doctype[^>]*>/i.test(raw)) {
    return raw.replace(/^(\s*<!doctype[^>]*>)/i, `$1<head>${HTML_PREVIEW_CSP}</head>`);
  }
  return `<head>${HTML_PREVIEW_CSP}</head>${raw}`;
}

interface TextData {
  start: number;
  total: number;
  text: string;
  etag: string | null;
  encoding: "utf-8" | "cp949";
  bom: boolean;
  eol: "lf" | "crlf";
  symlink: boolean;
}

type Loaded = { kind: "text"; data: TextData } | { kind: "binary" } | { kind: "error"; message: string };

/** What was typed and not saved, by path. A window closed or a page left keeps it until the file
 *  is opened again; the file's etag goes with it, so saving still notices a file that changed. */
const drafts = new Map<string, { draft: string; data: TextData }>();
export const forgetDraft = (path: string) => void drafts.delete(path);

async function fetchPiece(path: string, range?: string, decode = false): Promise<Loaded> {
  const url = `${contentUrl(path)}${decode ? "&decode=1" : ""}`;
  let response: Response;
  try {
    response = await fetch(url, {
      headers: withKey(range && !decode ? { range } : {}),
      credentials: "same-origin",
      cache: "no-store",
    });
  } catch {
    return { kind: "error", message: t.unreachable };
  }
  if (!response.ok) {
    let message = t.cannotRead;
    try {
      message = (await response.json()).message ?? message;
    } catch {
      // not JSON
    }
    return { kind: "error", message };
  }
  const ct = response.headers.get("content-type") ?? "";
  if (!ct.startsWith("text/plain") && !ct.startsWith("image/svg+xml")) {
    await response.body?.cancel();
    return { kind: "binary" };
  }
  const etag = response.headers.get("etag");
  const encoding: "utf-8" | "cp949" =
    response.headers.get("x-labdeck-encoding")?.toLowerCase() === "cp949" ? "cp949" : "utf-8";
  const bom = response.headers.get("x-labdeck-bom") === "1";
  const eol: "lf" | "crlf" = response.headers.get("x-labdeck-eol")?.toLowerCase() === "crlf" ? "crlf" : "lf";
  const symlink = response.headers.get("x-labdeck-symlink") === "1";

  let bytes = new Uint8Array(await response.arrayBuffer());
  const match = /bytes (\d+)-\d+\/(\d+)/.exec(response.headers.get("content-range") ?? "");
  let start = match ? Number(match[1]) : 0;
  const total = match ? Number(match[2]) : bytes.length;

  // For non-UTF-8 files (CP949) small enough to decode on server, fetch server-decoded UTF-8.
  if (!decode && encoding === "cp949" && total <= EDIT_LIMIT) {
    return fetchPiece(path, undefined, true);
  }

  if (start > 0) {
    const newline = bytes.indexOf(10);
    if (newline >= 0 && newline < bytes.length - 1) {
      bytes = bytes.subarray(newline + 1);
      start += newline + 1;
    }
  }
  const decoder = new TextDecoder(encoding === "cp949" && !decode ? "euc-kr" : "utf-8");
  let text = decoder.decode(bytes);
  if (!decode && eol === "crlf") {
    text = text.replace(/\r\n/g, "\n");
  }
  return { kind: "text", data: { start, total, text, etag, encoding, bom, eol, symlink } };
}

async function saveText(
  path: string,
  text: string,
  ifMatch: string | null,
  meta: { encoding: "utf-8" | "cp949"; bom: boolean; eol: "lf" | "crlf" },
): Promise<{ ok: true; etag: string | null } | { ok: false; conflict: boolean; message: string }> {
  const params = new URLSearchParams();
  params.set("path", path);
  params.set("overwrite", "1");
  params.set("edit", "1");
  if (ifMatch) params.set("if_match", ifMatch);
  if (meta.encoding === "cp949") params.set("encoding", "cp949");
  if (meta.bom) params.set("bom", "1");
  if (meta.eol === "crlf") params.set("eol", "crlf");

  try {
    const resp = await fetch(`/api/files/content?${params.toString()}`, {
      method: "PUT",
      headers: withKey({ "content-type": "text/plain; charset=utf-8" }),
      credentials: "same-origin",
      body: text,
    });
    if (resp.ok) {
      let etag: string | null = null;
      try {
        etag = (await resp.json()).etag ?? null;
      } catch {
        // ignore
      }
      return { ok: true, etag };
    }
    let code = "";
    let message = t.cannotRead;
    try {
      const data = await resp.json();
      code = data.error ?? "";
      message = data.message ?? message;
    } catch {
      // ignore
    }
    return { ok: false, conflict: resp.status === 409 && code === "changed", message };
  } catch {
    return { ok: false, conflict: false, message: t.unreachable };
  }
}

function TextAndCodePane({
  path,
  name,
  viewKind,
  onDirtyChange,
  onSaved,
  startEditing = false,
  onLeaveEdit,
}: {
  path: string;
  name: string;
  viewKind: "markdown" | "csv" | "html" | "text";
  onDirtyChange?: (dirty: boolean) => void;
  onSaved?: () => void;
  /** Opened by a viewer's edit button: the editor at once, and back to the viewer after. */
  startEditing?: boolean;
  onLeaveEdit?: () => void;
}) {
  const kept = useRef(drafts.get(path)).current;
  const [loaded, setLoaded] = useState<Loaded | null>(kept ? { kind: "text", data: kept.data } : null);
  const [wrap, setWrap] = useState(true);
  const [sourceMode, setSourceMode] = useState(false);
  const [editing, setEditing] = useState(Boolean(kept));
  const [draft, setDraft] = useState(kept?.draft ?? "");
  const [saving, setSaving] = useState(false);
  const [saveNote, setSaveNote] = useState("");
  const [saveError, setSaveError] = useState("");
  const [conflict, setConflict] = useState(false);
  const box = useRef<HTMLPreElement>(null);
  const keep = useRef<"end" | number | null>("end");

  const isRich = viewKind === "markdown" || viewKind === "csv" || viewKind === "html";
  const dirty = editing && loaded?.kind === "text" && draft !== loaded.data.text;

  useEffect(() => {
    onDirtyChange?.(dirty);
    return () => onDirtyChange?.(false);
  }, [dirty, onDirtyChange]);

  useEffect(() => {
    if (dirty) drafts.set(path, { draft, data: loaded.data });
    else drafts.delete(path);
  }, [dirty, draft, loaded, path]);

  const load = useCallback(() => {
    keep.current = isRich ? null : "end";
    setConflict(false);
    setSaveNote("");
    setSaveError("");
    const range = `bytes=-${isRich ? RICH_LIMIT : PIECE}`;
    fetchPiece(path, range).then((res) => {
      setLoaded(res);
      if (editing) {
        if (res.kind === "text" && !res.data.symlink && res.data.total <= EDIT_LIMIT) {
          setDraft(res.data.text);
        } else {
          setEditing(false);
        }
      }
    });
  }, [path, isRich, editing]);

  useEffect(() => {
    if (kept) return;
    let alive = true;
    setEditing(false);
    setSourceMode(false);
    setConflict(false);
    setSaveNote("");
    setSaveError("");
    keep.current = isRich ? null : "end";
    fetchPiece(path, `bytes=-${isRich ? RICH_LIMIT : PIECE}`).then((res) => {
      if (alive) setLoaded(res);
    });
    return () => {
      alive = false;
    };
  }, [path, isRich, kept]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el || keep.current === null) return;
    el.scrollTop = keep.current === "end" ? el.scrollHeight : el.scrollHeight - keep.current;
    keep.current = null;
  }, [loaded, wrap, sourceMode, editing]);

  async function earlier() {
    if (loaded?.kind !== "text") return;
    const { start, total, text, etag, encoding, bom, eol, symlink } = loaded.data;
    const more = await fetchPiece(path, `bytes=${Math.max(0, start - PIECE)}-${start - 1}`);
    if (more.kind !== "text") return setLoaded(more);
    if (box.current) keep.current = box.current.scrollHeight - box.current.scrollTop;
    setLoaded({
      kind: "text",
      data: { start: more.data.start, total, text: more.data.text + text, etag, encoding, bom, eol, symlink },
    });
  }

  async function enterEdit() {
    if (loaded?.kind !== "text") return;
    if (loaded.data.symlink || loaded.data.total > EDIT_LIMIT) return;
    // Always fetch full decoded file from byte 0 before editing so encoding/BOM/EOL and full binary checks are exact.
    if (loaded.data.start > 0 || loaded.data.encoding === "cp949" || loaded.data.bom || loaded.data.eol === "crlf") {
      const full = await fetchPiece(path, undefined, true);
      if (full.kind !== "text") return setLoaded(full);
      if (full.data.symlink || full.data.total > EDIT_LIMIT) {
        setLoaded(full);
        return;
      }
      setLoaded(full);
      setDraft(full.data.text);
    } else {
      setDraft(loaded.data.text);
    }
    setConflict(false);
    setSaveNote("");
    setSaveError("");
    setEditing(true);
  }

  const asked = useRef(startEditing && !kept);
  useEffect(() => {
    if (!asked.current || loaded?.kind !== "text") return;
    asked.current = false;
    void enterEdit();
  }, [loaded]);

  const doSave = useCallback(
    async (force = false) => {
      if (loaded?.kind !== "text" || saving) return;
      if (loaded.data.symlink) {
        setSaveError(t.symlinkCannotEdit);
        return;
      }
      setSaving(true);
      setConflict(false);
      setSaveError("");
      setSaveNote(t.saving);
      const { encoding, bom, eol, symlink } = loaded.data;
      const res = await saveText(path, draft, force ? null : loaded.data.etag, { encoding, bom, eol });
      setSaving(false);
      if (res.ok) {
        // Also where the window was closed while the file was being saved.
        if (drafts.get(path)?.draft === draft) drafts.delete(path);
        setLoaded({
          kind: "text",
          data: {
            start: 0,
            total: new TextEncoder().encode(draft).length,
            text: draft,
            etag: res.etag,
            encoding,
            bom,
            eol,
            symlink,
          },
        });
        setSaveNote(t.saved);
        onSaved?.();
      } else if (res.conflict) {
        setConflict(true);
        setSaveNote("");
      } else {
        setSaveNote("");
        setSaveError(res.message);
      }
    },
    [loaded, saving, path, draft, onSaved],
  );

  const tools = useRef<HTMLDivElement>(null);
  // Cmd+S / Ctrl+S inside editor (only when dirty and not already saving)
  useEffect(() => {
    if (!editing) return;
    const onKey = (e: KeyboardEvent) => {
      if (putAway(tools.current)) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (dirty && !saving) void doSave(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editing, dirty, saving, doSave]);

  const highlighted = useMemo(() => {
    if (loaded?.kind !== "text") return null;
    if (loaded.data.text.length > HIGHLIGHT_LIMIT || !isHighlightable(name)) return null;
    return tokenizeCode(loaded.data.text, name);
  }, [loaded, name]);

  const csvData = useMemo(() => {
    if (viewKind !== "csv" || loaded?.kind !== "text" || loaded.data.start !== 0) return null;
    const delim = extensionOf(name) === "tsv" ? "\t" : ",";
    return parseCsv(loaded.data.text, delim);
  }, [viewKind, loaded, name]);

  const safeHtmlDoc = useMemo(() => {
    if (viewKind !== "html" || loaded?.kind !== "text") return "";
    return sandboxHtml(loaded.data.text);
  }, [viewKind, loaded]);

  if (!loaded) return <p className="empty-note">{strings.loading}</p>;
  if (loaded.kind === "error") {
    return (
      <div className="notice bad" role="alert">
        {loaded.message}
      </div>
    );
  }
  if (loaded.kind === "binary") {
    return (
      <div className="empty-state">
        <p>{t.cannotShow}</p>
      </div>
    );
  }

  const { start, total, text, encoding, bom, eol, symlink } = loaded.data;
  const canEdit = total <= EDIT_LIMIT && !symlink;
  const showRendered = isRich && start === 0 && !sourceMode && !editing;
  const formatTags = [
    encoding === "cp949" ? "CP949" : bom ? "UTF-8 BOM" : null,
    eol === "crlf" ? "CRLF" : null,
  ].filter(Boolean);

  return (
    <>
      <div className="fileview-tools" ref={tools}>
        <span className="num meta">{fileSize(total)}</span>
        {formatTags.length > 0 && <span className="num meta">· {formatTags.join(" · ")}</span>}
        {viewKind === "csv" && csvData && showRendered && (
          <span className="num meta">
            · {t.csvRows(csvData.rows.length, csvData.rows[0]?.length ?? 0)}
          </span>
        )}
        {start > 0 && !editing && (
          <button type="button" className="btn" onClick={earlier}>
            {t.earlier}
          </button>
        )}
        {saveNote && <span className="meta editor-status">{saveNote}</span>}
        <span className="spacer" />
        {editing ? (
          <>
            <button
              type="button"
              className="btn"
              onClick={() => {
                forgetDraft(path);
                setEditing(false);
                setConflict(false);
                setSaveNote("");
                setSaveError("");
                onLeaveEdit?.();
              }}
            >
              {t.discardChanges}
            </button>
            <button type="button" className="btn primary" disabled={saving || !dirty} onClick={() => void doSave(false)}>
              {t.saveChanges}
            </button>
          </>
        ) : (
          <>
            {isRich && start === 0 && (
              <button type="button" className="btn" aria-pressed={sourceMode} onClick={() => setSourceMode(!sourceMode)}>
                {t.source}
              </button>
            )}
            {!showRendered && (
              <button type="button" className="btn" aria-pressed={wrap} onClick={() => setWrap(!wrap)}>
                {t.wrap}
              </button>
            )}
            <button
              type="button"
              className="btn"
              disabled={!canEdit}
              title={symlink ? t.symlinkCannotEdit : canEdit ? t.edit : t.tooLargeToEdit}
              onClick={() => void enterEdit()}
            >
              {t.edit}
            </button>
            <button type="button" className="btn" onClick={load}>
              {t.refresh}
            </button>
          </>
        )}
      </div>

      {saveError && (
        <div className="files-banner bad" role="alert">
          <span>{saveError}</span>
          <button
            type="button"
            className="banner-close"
            aria-label={strings.common.cancel}
            onClick={() => setSaveError("")}
          >
            ×
          </button>
        </div>
      )}

      {conflict && (
        <div className="files-banner bad" role="alert">
          <span>{t.conflictChanged}</span>
          <div className="conflict-inline-actions">
            <button
              type="button"
              className="tb-btn"
              onClick={() => {
                setConflict(false);
                setSaveError("");
                fetchPiece(path, undefined, true).then((res) => {
                  setLoaded(res);
                  if (res.kind === "text" && !res.data.symlink && res.data.total <= EDIT_LIMIT) {
                    setDraft(res.data.text);
                  } else {
                    setEditing(false);
                  }
                });
              }}
            >
              {t.reloadFromDisk}
            </button>
            <button type="button" className="tb-btn danger" onClick={() => void doSave(true)}>
              {t.forceOverwrite}
            </button>
          </div>
        </div>
      )}

      {editing ? (
        <textarea
          className="fileview-editor num"
          aria-label={t.editing}
          spellCheck={false}
          value={draft}
          onChange={(e) => {
            setDraft(e.target.value);
            setSaveNote("");
            setSaveError("");
          }}
        />
      ) : showRendered && viewKind === "markdown" ? (
        <div className="fileview-md md">
          <Markdown remarkPlugins={MD_PLUGINS} components={SAFE_MD_COMPONENTS}>
            {text}
          </Markdown>
        </div>
      ) : showRendered && viewKind === "csv" && csvData ? (
        <div className="fileview-csv">
          <table className="csv-table num">
            {csvData.rows.length > 0 && (
              <thead>
                <tr>
                  <th className="csv-rn">#</th>
                  {csvData.rows[0].map((cell, ci) => (
                    <th key={ci}>{cell}</th>
                  ))}
                </tr>
              </thead>
            )}
            <tbody>
              {csvData.rows.slice(1).map((r, ri) => (
                <tr key={ri}>
                  <td className="csv-rn">{ri + 1}</td>
                  {r.map((cell, ci) => (
                    <td key={ci}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : showRendered && viewKind === "html" ? (
        <div className="fileview-html-wrap">
          <div className="html-sandbox-bar">{t.htmlSandboxNote}</div>
          {/* Empty sandbox + injected CSP meta + no-referrer blocks all scripts, forms, popups, same-origin access, and network fetches. */}
          <iframe
            className="fileview-frame"
            title={name}
            sandbox=""
            referrerPolicy="no-referrer"
            srcDoc={safeHtmlDoc}
          />
        </div>
      ) : (
        <pre ref={box} className={`fileview-text num${wrap ? " wrap" : ""}`} data-testid="file-text" tabIndex={0}>
          {highlighted
            ? highlighted.map((tok, i) =>
                tok.kind === "plain" ? (
                  tok.text
                ) : (
                  <span key={i} className={`tok-${tok.kind}`}>
                    {tok.text}
                  </span>
                ),
              )
            : text}
        </pre>
      )}
    </>
  );
}

export interface FilePreviewBodyProps {
  path: string;
  zoom: number;
  onZoom: (z: number) => void;
  onDirtyChange?: (dirty: boolean) => void;
  onSaved?: () => void;
}

interface ViewerProps extends FilePreviewBodyProps {
  name: string;
  url: string;
}

function ImageViewer({ name, url }: ViewerProps) {
  const [actual, setActual] = useState(false);
  return (
    <div className={`fileview-image${actual ? " actual" : ""}`} onClick={() => setActual(!actual)}>
      <img src={url} alt={name} />
    </div>
  );
}

function PdfViewer({ url, zoom, onZoom }: ViewerProps) {
  const [broken, setBroken] = useState(false);
  return (
    <>
      <PdfPages url={url} zoom={zoom} onZoom={onZoom} onError={() => setBroken(true)} />
      {broken && (
        <div className="notice bad" role="alert">
          {strings.papers.cannotOpen}
        </div>
      )}
    </>
  );
}

const rendered = (viewKind: "markdown" | "html") =>
  function Rendered({ path, name, onDirtyChange, onSaved }: ViewerProps) {
    return <TextAndCodePane path={path} name={name} viewKind={viewKind} onDirtyChange={onDirtyChange} onSaved={onSaved} />;
  };

/** Text of any kind and size: the server says from the content which view it gets. */
function AnyText({ path, name, onDirtyChange, onSaved }: ViewerProps) {
  const viewKind = viewAs(name) === "csv" ? "csv" : "text";
  return (
    <TextFile
      path={path}
      editLimit={EDIT_LIMIT}
      startEditing={drafts.has(path)}
      pane={(editing, leave) => (
        <TextAndCodePane
          path={path}
          name={name}
          viewKind={viewKind}
          startEditing={editing}
          onLeaveEdit={leave}
          onDirtyChange={onDirtyChange}
          onSaved={onSaved}
        />
      )}
    />
  );
}

/** Which component shows each kind of file. Heavy ones are lazy. */
const VIEWERS: Record<ViewKind, ComponentType<ViewerProps>> = {
  image: ImageViewer,
  pdf: PdfViewer,
  video: ({ url }) => <video className="fileview-media" src={url} controls playsInline />,
  audio: ({ url }) => <audio className="fileview-audio" src={url} controls />,
  markdown: rendered("markdown"),
  html: rendered("html"),
  gds: ({ path }) => <GdsView path={path} />,
  office: ({ path }) => <OfficeView path={path} old={false} />,
  oldOffice: ({ path }) => <OfficeView path={path} old />,
  archive: ({ path }) => <ArchiveView path={path} />,
  numpy: ({ path }) => <NpyView path={path} />,
  csv: AnyText,
  text: AnyText,
};

export function FilePreviewBody(props: FilePreviewBodyProps) {
  const Viewer = VIEWERS[viewAs(baseName(props.path))];
  return <Viewer key={props.path} {...props} name={baseName(props.path)} url={keyed(contentUrl(props.path))} />;
}
