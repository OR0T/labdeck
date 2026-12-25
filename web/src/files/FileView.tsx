import { Suspense, useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { FilePreviewBody, forgetDraft, ZoomButtons } from "./FilePreviewBody";
import { baseName, folderOf, folderUrl, viewAs } from "./format";
import { download, openInTab } from "./open";
import { safeDisplayName } from "./types";
import "../ui/tool.css";
import "./files.css";

const t = strings.files;

export default function FileView() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "/";
  const name = baseName(path);
  const kind = viewAs(name);
  const [zoom, setZoom] = useState(1);
  const [dirty, setDirty] = useState(false);

  useEffect(() => {
    if (!dirty) return;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => window.removeEventListener("beforeunload", onBeforeUnload);
  }, [dirty]);

  return (
    <div className="fileview">
      <header className="fileview-head">
        <Link
          className="head-btn"
          to={folderUrl(folderOf(path))}
          aria-label={t.toFolder}
          onClick={(e) => {
            if (dirty && !window.confirm(t.unsavedConfirm)) e.preventDefault();
            else forgetDraft(path);
          }}
        >
          ‹
        </Link>
        <h1 className="ellipsis">{safeDisplayName(name)}</h1>
        {kind === "pdf" && (
          <Suspense fallback={null}>
            <ZoomButtons zoom={zoom} onZoom={setZoom} />
          </Suspense>
        )}
        {kind === "pdf" && (
          <button type="button" className="btn" onClick={() => void openInTab(path)}>
            {t.newTab}
          </button>
        )}
        <button type="button" className="btn" onClick={() => void download(path).catch(() => undefined)}>
          {t.download}
        </button>
      </header>
      <FilePreviewBody path={path} zoom={zoom} onZoom={setZoom} onDirtyChange={setDirty} />
    </div>
  );
}
