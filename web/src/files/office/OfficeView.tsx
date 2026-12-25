// An office file, read by the server and drawn here with the page's own elements. Nothing from
// the file is ever set as HTML.

import { useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import { strings } from "../../strings";
import { download } from "../open";
import DocView from "./DocView";
import { FileOf } from "./media";
import SheetView from "./SheetView";
import SlidesView from "./SlidesView";
import type { Model } from "./types";
import "./office.css";

const t = strings.office;

const REFUSED: Record<string, string> = {
  old_format: t.oldFormat,
  encrypted: t.encrypted,
  broken: t.broken,
  too_large: t.tooLarge,
};

function Note({ path, message }: { path: string; message: string }) {
  return (
    <div className="office-note">
      <p role="alert">{message}</p>
      <button type="button" className="btn primary" onClick={() => void download(path).catch(() => undefined)}>
        {strings.files.download}
      </button>
    </div>
  );
}

export default function OfficeView({ path, old }: { path: string; old?: boolean }) {
  const [loaded, setLoaded] = useState<{ model: Model } | { error: string } | null>(null);

  useEffect(() => {
    if (old) return;
    let alive = true;
    setLoaded(null);
    api.get<Model>(`/api/files/office?path=${encodeURIComponent(path)}`).then(
      (model) => alive && setLoaded({ model }),
      (error) => {
        if (!alive) return;
        const message = error instanceof ApiError ? (REFUSED[error.code] ?? error.message) : strings.files.unreachable;
        setLoaded({ error: message });
      },
    );
    return () => {
      alive = false;
    };
  }, [path, old]);

  if (old) return <Note path={path} message={t.oldFormat} />;
  if (!loaded) return <p className="empty-note">{t.reading}</p>;
  if ("error" in loaded) return <Note path={path} message={loaded.error} />;
  const { model } = loaded;
  return (
    <FileOf.Provider value={{ path, stamp: model.stamp }}>
      <div className="office">
        {model.truncated && <p className="office-truncated">{t.truncated}</p>}
        {model.type === "doc" ? <DocView model={model} /> : model.type === "slides" ? <SlidesView model={model} /> : <SheetView path={path} book={model} />}
      </div>
    </FileOf.Provider>
  );
}
