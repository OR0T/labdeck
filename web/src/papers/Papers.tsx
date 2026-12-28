import { useEffect, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { api, ApiError } from "../api";
import { fileSize } from "../files/format";
import { openPath, START_TRIES } from "../reviews/Reviews";
import { strings } from "../strings";
import { ago } from "../time";
import { Tool } from "../ui/Tool";
import { crumbs, listing, search } from "./library";
import "../screens/screens.css";
import "../files/files.css";
import "./papers.css";

const t = strings.papers;

export interface Paper {
  path: string;
  name: string;
  folder: string;
  size: number;
  modified: number;
  notes: boolean;
  /** Its id in Sunlight, once it was handed over. */
  reader_id?: string;
}
export interface Library {
  folder: string;
  papers: Paper[];
  /** There are more PDFs than are listed. */
  more?: boolean;
  /** The port of a running reader that takes PDFs, if any. */
  reader: number | null;
  /** None runs, and labdeck can start one. */
  can_start: boolean;
  /** What labdeck does to Sunlight before it starts it: installs it, or brings it up to date. */
  preparing?: "install" | "update" | null;
  /** Why labdeck could not install Sunlight. */
  setup_error?: string | null;
}

export const readerPath = (path: string) => `/papers/view?path=${encodeURIComponent(path)}`;
const inReaderPath = (path: string) => `/papers/open?path=${encodeURIComponent(path)}`;
/** Opens a paper Sunlight already has, there; in labdeck's reader if that does not work. */
export function OpenInReader() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "";
  const navigate = useNavigate();
  useEffect(() => {
    let over = false;
    api.post<{ port: number; path: string }>(`/api/papers/send?path=${encodeURIComponent(path)}`).then(
      (sent) => !over && navigate(openPath(sent.port, "Sunlight", sent.path, "papers"), { replace: true }),
      () => !over && navigate(readerPath(path), { replace: true }),
    );
    return () => {
      over = true;
    };
  }, [path, navigate]);
  return (
    <p className="empty-note" role="status">
      {t.opening}
    </p>
  );
}

export default function Papers() {
  const [library, setLibrary] = useState<Library | null>(null);
  const [error, setError] = useState("");
  const [params, setParams] = useSearchParams();
  const dir = params.get("dir") ?? "";
  // While it is typed the text is kept here: the address follows a moment later, and a box
  // set back to it would break up a Hangul syllable being put together.
  const [typed, setTyped] = useState<string | null>(null);
  const query = typed ?? params.get("q") ?? "";

  const [starting, setStarting] = useState(false);

  useEffect(() => {
    let over = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Sunlight is part of this screen: when none runs it is started, and looked for until
    // it listens.
    const wait = (tries: number) => {
      timer = setTimeout(() => {
        api.get<Library>("/api/papers").then(
          (found) => {
            if (over) return;
            setLibrary(found);
            if (found.reader || found.setup_error || tries <= 1) setStarting(false);
            // An install takes longer than a start, and is waited for as long as it goes on.
            else wait(found.preparing ? tries : tries - 1);
          },
          () => !over && setStarting(false),
        );
      }, 1000);
    };
    api.get<Library>("/api/papers").then(
      (found) => {
        if (over) return;
        setLibrary(found);
        if (!found.can_start) return;
        setStarting(true);
        api.post("/api/papers/reader/start").then(
          () => !over && wait(START_TRIES),
          () => !over && setStarting(false),
        );
      },
      (e) => !over && setError(e instanceof ApiError ? e.message : t.unreachable),
    );
    return () => {
      over = true;
      clearTimeout(timer);
    };
  }, []);

  const papers = library?.papers ?? [];
  const searching = query.trim() !== "";
  const { folders, files } = searching ? { folders: [], files: search(papers, query) } : listing(papers, dir);
  const inFolder = (path: string) => `/papers${path ? `?dir=${encodeURIComponent(path)}` : ""}`;
  const onSearch = (text: string) => {
    setTyped(text);
    const next = new URLSearchParams(params);
    if (text) next.set("q", text);
    else next.delete("q");
    setParams(next, { replace: true });
  };

  return (
    <Tool
      title={t.title}
      className="papers files"
      actions={
        <>
          <input className="tool-search" type="search" aria-label={t.search} placeholder={t.search} value={query} onChange={(e) => onSearch(e.target.value)} onBlur={() => setTyped(null)} />
          {library?.reader && (
            <Link className="btn" to={openPath(library.reader, "Sunlight", "/", "papers")}>
              {t.openReader}
            </Link>
          )}
        </>
      }
    >
      {starting && !library?.reader && (
        <p className="starting" role="status">
          {library?.preparing === "install" ? t.installing : t.starting}
        </p>
      )}
      {!starting && !library?.reader && library?.setup_error && (
        <p className="starting" role="status">
          {t.installFailed(library.setup_error)}
        </p>
      )}
      {!searching && (
        <nav className="crumbs" aria-label={t.where}>
          <span>
            <Link to={inFolder("")}>{t.title}</Link>
          </span>
          {crumbs(dir).map((crumb) => (
            <span key={crumb.path}>
              <span aria-hidden="true">/</span>
              <Link to={inFolder(crumb.path)}>{crumb.name}</Link>
            </span>
          ))}
        </nav>
      )}
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {library && papers.length === 0 && <p className="empty-note">{t.none(library.folder)}</p>}
      {library?.more && <p className="empty-note">{t.more(papers.length)}</p>}
      {library && papers.length > 0 && folders.length + files.length === 0 && <p className="empty-note">{searching ? t.noMatch : t.emptyFolder}</p>}
      {folders.length + files.length > 0 && (
        <div className="group dense">
          {folders.map((folder) => (
            <Link className="dense-row" data-testid="paper-folder" key={folder.path} to={inFolder(folder.path)}>
              <span className="kind dir" aria-hidden="true">
                ▸
              </span>
              <span className="name ellipsis">{folder.name}</span>
              <span className="num meta">{t.count(folder.count)}</span>
            </Link>
          ))}
          {files.map((paper) => {
            const body = (
              <>
                <span className="kind" aria-hidden="true" />
                <span className="paper-text">
                  <span className="name ellipsis">{paper.name}</span>
                  {searching && paper.folder && <span className="paper-meta ellipsis">{paper.folder}</span>}
                </span>
                {paper.reader_id && <span className="paper-tag reader">{t.inReader}</span>}
                {paper.notes && <span className="paper-tag">{t.hasNotes}</span>}
                <span className="num meta">{fileSize(paper.size)}</span>
                <span className="num meta when">{ago(paper.modified)}</span>
              </>
            );
            // A paper Sunlight has opens there while it runs; labdeck's own reader is beside it.
            return paper.reader_id && library?.reader ? (
              <div className="dense-row linked" data-testid="paper" key={paper.path}>
                <Link className="paper-main dense-row" to={inReaderPath(paper.path)}>
                  {body}
                </Link>
                <Link className="btn paper-plain" to={readerPath(paper.path)}>
                  {t.plain}
                </Link>
              </div>
            ) : (
              <Link className="dense-row" data-testid="paper" key={paper.path} to={readerPath(paper.path)}>
                {body}
              </Link>
            );
          })}
        </div>
      )}
    </Tool>
  );
}
