import { useCallback, useEffect, useRef, useState, type ChangeEvent } from "react";
import { Link, Navigate, useSearchParams } from "react-router-dom";
import { api, ApiError } from "../api";
import { readPref, writePref } from "../prefs";
import { strings } from "../strings";
import { ago } from "../time";
import { Dialog } from "../ui/Dialog";
import { contentUrl, crumbs, fileSize, folderUrl, join, viewUrl } from "./format";
import "../screens/screens.css";
import "./files.css";

const t = strings.files;

interface Entry {
  name: string;
  kind: "dir" | "file" | "other";
  size: number;
  modified: number;
  hidden: boolean;
}

interface Listing {
  path: string;
  parent: string | null;
  entries: Entry[];
  truncated: boolean;
}

/** Sends one file; resolves to the HTTP status so the caller can ask about a 409. */
function put(path: string, file: File, overwrite: boolean, onProgress: (fraction: number) => void): Promise<{ status: number; message: string }> {
  return new Promise((done) => {
    const request = new XMLHttpRequest();
    request.open("PUT", contentUrl(path) + (overwrite ? "&overwrite=1" : ""));
    request.upload.onprogress = (event) => event.lengthComputable && onProgress(event.loaded / event.total);
    request.onload = () => {
      let message = "";
      try {
        message = JSON.parse(request.responseText).message ?? "";
      } catch {
        // not a JSON body
      }
      done({ status: request.status, message });
    };
    request.onerror = () => done({ status: 0, message: t.uploadFailed });
    request.send(file);
  });
}

export function Crumbs({ path }: { path: string }) {
  return (
    <nav className="crumbs num" aria-label={t.path}>
      {crumbs(path).map((crumb, index) => (
        <span key={crumb.path}>
          {index > 1 && <span aria-hidden="true">/</span>}
          <Link to={folderUrl(crumb.path)}>{crumb.name}</Link>
        </span>
      ))}
    </nav>
  );
}

export default function Files() {
  const [params] = useSearchParams();
  const asked = params.get("path");
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState("");
  const [showHidden, setShowHidden] = useState(() => readPref("files.hidden", false));
  const [progress, setProgress] = useState<{ name: string; fraction: number } | null>(null);
  const [replacing, setReplacing] = useState<{ file: File; answer: (yes: boolean) => void } | null>(null);
  const picker = useRef<HTMLInputElement>(null);

  // The tab itself has no folder in its address: go back to where the user was.
  const remembered = asked === null ? readPref<string | null>("files.last", null) : null;

  // Only the answer to the latest question is drawn; a slow one for another folder is dropped.
  const question = useRef(0);
  const load = useCallback(
    (keepError = false) => {
      if (remembered) return;
      const mine = ++question.current;
      const query = asked === null ? "" : `?path=${encodeURIComponent(asked)}`;
      api.get<Listing>(`/api/files/list${query}`).then(
        (found) => {
          if (mine !== question.current) return;
          setListing(found);
          if (!keepError) setError("");
          writePref("files.last", found.path);
        },
        (e) => {
          if (mine !== question.current) return;
          setListing(null);
          setError(e instanceof ApiError ? e.message : String(e));
        },
      );
    },
    [asked, remembered],
  );
  useEffect(() => load(), [load]);

  if (remembered) return <Navigate to={folderUrl(remembered)} replace />;

  async function upload(event: ChangeEvent<HTMLInputElement>) {
    const files = [...(event.target.files ?? [])];
    event.target.value = ""; // so the same file can be picked again
    if (!listing) return;
    let failed = false;
    setError("");
    for (const file of files) {
      const target = join(listing.path, file.name);
      setProgress({ name: file.name, fraction: 0 });
      const report = (fraction: number) => setProgress({ name: file.name, fraction });
      let result = await put(target, file, false, report);
      if (result.status === 409) {
        const yes = await new Promise<boolean>((answer) => setReplacing({ file, answer }));
        setReplacing(null);
        if (!yes) continue;
        result = await put(target, file, true, report);
      }
      if (result.status !== 201) {
        setError(result.message || t.uploadFailed);
        failed = true;
        break;
      }
    }
    setProgress(null);
    load(failed);
  }

  function toggleHidden() {
    writePref("files.hidden", !showHidden);
    setShowHidden(!showHidden);
  }

  const shown = listing?.entries.filter((entry) => showHidden || !entry.hidden) ?? [];
  return (
    <div className="page files">
      <header className="page-head">
        <h1>{t.title}</h1>
        <div className="files-actions">
          <button className="btn" aria-pressed={showHidden} onClick={toggleHidden}>
            {t.hidden}
          </button>
          <button className="btn primary" disabled={!listing || !!progress} onClick={() => picker.current?.click()}>
            {t.upload}
          </button>
          <input ref={picker} className="visually-hidden" type="file" multiple aria-label={t.uploadLabel} onChange={upload} />
        </div>
      </header>
      <Crumbs path={listing?.path ?? asked ?? "/"} />
      {progress && (
        <div className="notice" role="status">
          {t.uploading(progress.name, Math.round(progress.fraction * 100))}
        </div>
      )}
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {listing && shown.length === 0 && <p className="empty-note">{t.empty}</p>}
      {shown.length > 0 && (
        <div className="group dense">
          {shown.map((entry) => {
            const path = join(listing!.path, entry.name);
            const body = (
              <>
                <span className={`kind ${entry.kind}`} aria-hidden="true">
                  {entry.kind === "dir" ? "▸" : ""}
                </span>
                <span className="name ellipsis">{entry.name}</span>
                {entry.kind === "file" && <span className="num meta">{fileSize(entry.size)}</span>}
                <span className="num meta when">{ago(entry.modified)}</span>
              </>
            );
            return entry.kind === "other" ? (
              <div className="dense-row muted" data-testid="file-row" key={entry.name}>
                {body}
              </div>
            ) : (
              <Link className="dense-row" data-testid="file-row" key={entry.name} to={entry.kind === "dir" ? folderUrl(path) : viewUrl(path)}>
                {body}
              </Link>
            );
          })}
        </div>
      )}
      {listing?.truncated && <p className="empty-note">{t.truncated}</p>}
      {replacing && (
        <Dialog title={t.replaceTitle} onClose={() => replacing.answer(false)}>
          <p>{t.replaceAsk(replacing.file.name)}</p>
          <div className="actions">
            <button className="btn" onClick={() => replacing.answer(false)}>
              {strings.common.cancel}
            </button>
            <button className="btn danger" onClick={() => replacing.answer(true)}>
              {t.replaceYes}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
