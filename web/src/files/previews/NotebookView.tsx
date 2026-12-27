// A Jupyter notebook to read: cells in order, outputs as they were saved. Nothing runs, and no
// HTML of the file's becomes part of the page.

import { useEffect, useState, type ReactNode } from "react";
import Markdown from "react-markdown";
import { strings } from "../../strings";
import { tokenizeCode } from "../preview";
import { HTML_PREVIEW_CSP, MD_PLUGINS, SAFE_MD_COMPONENTS } from "../safeRender";
import { ansiRuns } from "../text/ansi";
import { rawText } from "../text/api";
import { parseNotebook, type Cell, type Notebook, type Output } from "./notebook";
import "../text/text.css";
import "./notebook.css";

const t = strings.previews;
/** Frames drawn in one notebook; each is a document of its own. */
const FRAMES = 30;
const HIGHLIGHT_LIMIT = 50_000;

function Code({ source, extension }: { source: string; extension: string }) {
  const tokens = source.length > HIGHLIGHT_LIMIT ? [{ kind: "plain", text: source }] : tokenizeCode(source, `cell${extension}`);
  return (
    <pre className="nb-code num">
      {tokens.map((token, i) =>
        token.kind === "plain" ? (
          token.text
        ) : (
          <span key={i} className={`tok-${token.kind}`}>
            {token.text}
          </span>
        ),
      )}
    </pre>
  );
}

function Shown({ output, framed }: { output: Output; framed: boolean }) {
  if (output.kind === "image") return <img className="nb-picture" src={output.src} alt={t.outputFrame} />;
  if (output.kind === "frame" && framed) {
    // No script, form or request: an empty sandbox, and a policy that stands before all of the output.
    return (
      <iframe className="nb-frame" title={t.outputFrame} sandbox="" referrerPolicy="no-referrer" srcDoc={`${HTML_PREVIEW_CSP}${output.html}`} />
    );
  }
  if (output.kind !== "text") return <p className="nb-note">{t.notRun(output.kind === "other" ? output.type : "HTML")}</p>;
  return (
    <>
      <pre className={`nb-output num${output.error ? " nb-error" : ""}`}>
        {ansiRuns(output.text).map((run, i) => (run.style ? <span key={i} className={run.style}>{run.text}</span> : run.text))}
      </pre>
      {output.cut && <p className="nb-note">{t.outputCut}</p>}
    </>
  );
}

function cells(notebook: Notebook) {
  let frames = 0;
  return notebook.cells.map((cell: Cell, i) => {
    if (cell.type === "markdown") {
      return (
        <div key={i} className="nb-cell md">
          <Markdown remarkPlugins={MD_PLUGINS} components={SAFE_MD_COMPONENTS}>
            {cell.source}
          </Markdown>
        </div>
      );
    }
    if (cell.type === "raw") {
      return (
        <div key={i} className="nb-cell">
          <pre className="nb-output num">{cell.source}</pre>
        </div>
      );
    }
    return (
      <section key={i} className="nb-cell" aria-label={t.cellCode(i + 1)}>
        <span className="nb-count num">[{cell.count ?? " "}]</span>
        <Code source={cell.source} extension={notebook.extension} />
        {cell.outputs.map((output, j) => (
          <Shown key={j} output={output} framed={output.kind !== "frame" || frames++ < FRAMES} />
        ))}
      </section>
    );
  });
}

export default function NotebookView({ path, original }: { path: string; original: ReactNode }) {
  // Null: the file is no notebook that can be read here, so its own viewer takes it.
  const [notebook, setNotebook] = useState<Notebook | null | undefined>(undefined);
  const [source, setSource] = useState(false);

  useEffect(() => {
    const stop = new AbortController();
    rawText(path, stop.signal).then(
      (json) => setNotebook(parseNotebook(json)),
      () => !stop.signal.aborted && setNotebook(null),
    );
    return () => stop.abort();
  }, [path]);

  if (notebook === undefined) return <p className="empty-note">{t.reading}</p>;
  if (notebook === null) return original;
  return (
    <>
      <div className="fileview-tools">
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => setSource(!source)}>
          {source ? t.notebook : t.original}
        </button>
      </div>
      {source ? (
        original
      ) : (
        <div className="nb-cells" tabIndex={0} aria-label={t.notebookView}>
          {notebook.cells.length === 0 ? <p className="empty-note">{t.emptyNotebook}</p> : cells(notebook)}
        </div>
      )}
    </>
  );
}
