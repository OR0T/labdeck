import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { fileSize } from "../files/format";
import { openPath } from "../reviews/Reviews";
import { strings } from "../strings";
import { ago } from "../time";
import "../screens/screens.css";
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

  return (
    <div className="page papers">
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
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {library && library.papers.length === 0 && <p className="empty-note">{t.none(library.folder)}</p>}
      {library && library.papers.length > 0 && (
        <div className="group">
          {library.papers.map((paper) => (
            <Link className="paper" data-testid="paper" key={paper.path} to={readerPath(paper.path)}>
              <span className="paper-name ellipsis">{paper.name}</span>
              <span className="paper-meta ellipsis">
                {paper.folder && `${paper.folder} · `}
                <span className="num">{fileSize(paper.size)}</span> · {ago(paper.modified)}
              </span>
              {paper.notes && <span className="paper-tag">{t.hasNotes}</span>}
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}
