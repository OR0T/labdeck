import { useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { api, ApiError } from "../api";
import { fileSize } from "../files/format";
import { openPath } from "../reviews/Reviews";
import { strings } from "../strings";
import { ago } from "../time";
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
}
export interface Library {
  folder: string;
  papers: Paper[];
  /** The port of a running reader that takes PDFs, if any. */
  reader: number | null;
}

export const readerPath = (path: string) => `/papers/view?path=${encodeURIComponent(path)}`;

export default function Papers() {
  const [library, setLibrary] = useState<Library | null>(null);
  const [error, setError] = useState("");
  const [params, setParams] = useSearchParams();
  const dir = params.get("dir") ?? "";
  const query = params.get("q") ?? "";

  useEffect(() => {
    let over = false;
    api.get<Library>("/api/papers").then(
      (found) => !over && setLibrary(found),
      (e) => !over && setError(e instanceof ApiError ? e.message : t.unreachable),
    );
    return () => {
      over = true;
    };
  }, []);

  const papers = library?.papers ?? [];
  const searching = query.trim() !== "";
  const { folders, files } = searching ? { folders: [], files: search(papers, query) } : listing(papers, dir);
  const inFolder = (path: string) => `/papers${path ? `?dir=${encodeURIComponent(path)}` : ""}`;
  const onSearch = (text: string) => {
    const next = new URLSearchParams(params);
    if (text) next.set("q", text);
    else next.delete("q");
    setParams(next, { replace: true });
  };

  return (
    <div className="page papers files">
      <header className="page-head">
        <div>
          <h1>{t.title}</h1>
        </div>
        {library?.reader && (
          <Link className="btn" to={openPath(library.reader, "Sunlight", "/")}>
            {t.openReader}
          </Link>
        )}
      </header>
      <input className="search" type="search" aria-label={t.search} placeholder={t.search} value={query} onChange={(e) => onSearch(e.target.value)} />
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
          {files.map((paper) => (
            <Link className="dense-row" data-testid="paper" key={paper.path} to={readerPath(paper.path)}>
              <span className="kind" aria-hidden="true" />
              <span className="paper-text">
                <span className="name ellipsis">{paper.name}</span>
                {searching && paper.folder && <span className="paper-meta ellipsis">{paper.folder}</span>}
              </span>
              {paper.notes && <span className="paper-tag">{t.hasNotes}</span>}
              <span className="num meta">{fileSize(paper.size)}</span>
              <span className="num meta when">{ago(paper.modified)}</span>
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}
