// What an archive holds, as folders that open and close. Nothing in it is unpacked.

import { useMemo, useState } from "react";
import { strings } from "../../strings";
import { fileSize } from "../format";
import { rows, tree, type Entry } from "./tree";
import { useJson } from "./useJson";
import "./archive.css";

const t = strings.previews;
/** Rows drawn at once; more come when asked for. */
const STEP = 500;
/** An archive of no more entries than this opens with every folder open. */
const ALL_OPEN = 300;

interface Listing {
  entries: Entry[];
  count: number;
  total: number;
  cut: boolean;
  partial: boolean;
}

export default function ArchiveView({ path }: { path: string }) {
  const loaded = useJson<Listing>(`/api/files/archive?path=${encodeURIComponent(path)}`);
  /** Folders turned the other way from how the archive opened. */
  const [turned, setTurned] = useState<Set<string>>(new Set());
  const [most, setMost] = useState(STEP);
  const listing = loaded && "data" in loaded ? loaded.data : null;
  const root = useMemo(() => (listing ? tree(listing.entries) : null), [listing]);

  if (!loaded) return <p className="empty-note">{t.reading}</p>;
  if ("error" in loaded) {
    return (
      <div className="notice bad" role="alert">
        {loaded.error}
      </div>
    );
  }
  const all = loaded.data.entries.length <= ALL_OPEN;
  const open = (key: string) => all !== turned.has(key);
  const shown = rows(root!, open, most + 1);
  const flip = (key: string) => {
    const next = new Set(turned);
    if (!next.delete(key)) next.add(key);
    setTurned(next);
  };

  return (
    <>
      <div className="fileview-tools">
        <span className="num meta">
          {t.entries(loaded.data.count)} · {t.unpacked(fileSize(loaded.data.total))}
        </span>
      </div>
      {loaded.data.partial && <div className="notice">{t.partial}</div>}
      {loaded.data.cut && <div className="notice">{t.listCut(loaded.data.entries.length)}</div>}
      <div className="arc-list" tabIndex={0} aria-label={t.contents}>
        {shown.length === 0 && <p className="empty-note">{t.emptyArchive}</p>}
        <ul>
          {shown.slice(0, most).map(({ node, depth }) => (
            <li key={node.key} className="arc-row" style={{ paddingLeft: `${Math.min(depth, 12) * 16}px` }}>
              {node.dir ? (
                <button type="button" className="arc-name arc-folder" aria-expanded={open(node.key)} onClick={() => flip(node.key)}>
                  <span aria-hidden="true" className="arc-mark">{open(node.key) ? "▾" : "▸"}</span>
                  {node.name}/
                </button>
              ) : (
                <span className="arc-name">
                  <span aria-hidden="true" className="arc-mark" />
                  {node.name}
                  {node.link && <span className="arc-link">{t.link}</span>}
                </span>
              )}
              <span className="arc-size num">{fileSize(node.size)}</span>
              <span className="arc-date num">{node.date}</span>
            </li>
          ))}
        </ul>
        {shown.length > most && (
          <button type="button" className="btn arc-more" onClick={() => setMost(most + STEP)}>
            {t.more}
          </button>
        )}
      </div>
    </>
  );
}
