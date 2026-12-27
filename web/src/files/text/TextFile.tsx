// A text file of any size. The server says what it is from its content; small source and
// plain text keep the editor, everything else gets the view made for it.

import { useEffect, useState, type ReactNode } from "react";
import { strings } from "../../strings";
import { ask, type Opened } from "./api";
import { JsonFile, Records } from "./JsonView";
import { LineViewer } from "./LineViewer";
import { ReportView } from "./ReportView";
import { TableFile } from "./TableFile";
import "./text.css";

/** The largest JSON file shown as a tree. */
const TREE_LIMIT = 8 << 20;

export interface TextFileProps {
  path: string;
  /** The largest file the editor takes. */
  editLimit: number;
  /** Something typed into the file earlier waits in the editor. */
  startEditing: boolean;
  /** The editor's own pane, also used to read small source files. */
  pane: (editing: boolean, leave: () => void) => ReactNode;
}

export default function TextFile({ path, editLimit, startEditing, pane }: TextFileProps) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const [error, setError] = useState("");
  const [editing, setEditing] = useState(startEditing);

  useEffect(() => {
    if (editing) return;
    const stop = new AbortController();
    ask<Opened>("open", path, {}, stop.signal)
      .then(setOpened)
      .catch((e: Error) => !stop.signal.aborted && setError(e.message));
    return () => stop.abort();
  }, [path, editing]);

  if (editing) return pane(true, () => setEditing(false));
  if (error) {
    return (
      <div className="notice bad" role="alert">
        {error}
      </div>
    );
  }
  if (!opened) return <p className="empty-note">{strings.loading}</p>;
  if (opened.kind === "binary") {
    return (
      <div className="empty-state">
        <p>{strings.files.cannotShow}</p>
      </div>
    );
  }
  const shown = viewer();
  return opened.report ? <ReportView path={path} opened={opened} original={shown} /> : shown;

  /** The viewer of what the file holds. */
  function viewer() {
    if (!opened) return null;
    if (opened.kind === "text" && !opened.gz && opened.size <= editLimit) return pane(false, () => undefined);

    const canEdit = !opened.gz && !opened.symlink && opened.size <= editLimit;
    const onEdit = canEdit ? () => setEditing(true) : undefined;
    const start = opened.kind === "log" ? "end" : "start";
    const lines = <LineViewer path={path} opened={opened} start={start} onEdit={onEdit} />;

    if (opened.kind === "table" && opened.table) {
      return <TableFile path={path} opened={opened} shape={opened.table} onEdit={onEdit} />;
    }
    if (opened.kind === "jsonl") return <Records path={path} opened={opened} onEdit={onEdit} />;
    if (opened.kind === "json") {
      if (opened.size <= TREE_LIMIT && !opened.cut) return <JsonFile path={path} opened={opened} onEdit={onEdit} />;
      return (
        <>
          <div className="notice">{strings.textFile.jsonTooBig}</div>
          {lines}
        </>
      );
    }
    return lines;
  }
}
