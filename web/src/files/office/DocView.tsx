// Word and Hangul documents: running text on paper of the width the file asks for.

import { useId, useMemo, type CSSProperties, type ReactNode } from "react";
import { strings } from "../../strings";
import { fonts, useMedia } from "./media";
import type { Block, DocModel, Paragraph, Run, Section, Table } from "./types";

const t = strings.office;
/** Points to CSS pixels. */
const PT = 4 / 3;

interface Base {
  font?: string | null;
  east?: string | null;
  size: number;
  id: string;
}

export function runStyle(run: Run, base: Pick<Base, "font" | "east">): CSSProperties {
  const style: CSSProperties = {};
  if (run.font || run.east) style.fontFamily = fonts(run.font ?? base.font, run.east ?? base.east);
  if (run.size) style.fontSize = run.size * PT * (run.sup || run.sub ? 0.7 : 1);
  if (run.b) style.fontWeight = 700;
  if (run.i) style.fontStyle = "italic";
  const lines = [run.u && "underline", run.s && "line-through"].filter(Boolean);
  if (lines.length) style.textDecoration = lines.join(" ");
  if (run.color) style.color = run.color;
  if (run.bg) style.backgroundColor = run.bg;
  if (run.sup) style.verticalAlign = "super";
  if (run.sub) style.verticalAlign = "sub";
  return style;
}

export function Mark({ run }: { run: Pick<Run, "label" | "w" | "h" | "alt"> }) {
  const what = t.marks[run.label ?? ""] ?? t.marks.object;
  return (
    <span className="office-mark" style={{ width: run.w ?? undefined, height: run.h ?? undefined }}>
      {t.notDrawn(what)}
      {run.alt ? ` (${run.alt})` : ""}
    </span>
  );
}

function Picture({ run }: { run: Run }) {
  const media = useMedia();
  return (
    <img
      className="office-picture"
      src={media(run.part ?? "")}
      alt={run.alt || t.picture}
      loading="lazy"
      width={run.w ?? undefined}
      height={run.h ?? undefined}
      style={run.w && run.h ? { aspectRatio: `${run.w} / ${run.h}` } : undefined}
    />
  );
}

export function inline(runs: Run[], base: Pick<Base, "font" | "east">, note?: (n: number) => ReactNode): ReactNode[] {
  return runs.map((run, i) => {
    switch (run.k) {
      case "text": {
        const style = runStyle(run, base);
        return run.href ? (
          <a key={i} style={style} href={run.href} target="_blank" rel="noopener noreferrer">
            {run.text}
          </a>
        ) : (
          <span key={i} style={style}>
            {run.text}
          </span>
        );
      }
      case "br":
        return <br key={i} />;
      case "tab":
        return (
          <span key={i} className="office-tab">
            {"\t"}
          </span>
        );
      case "img":
        return <Picture key={i} run={run} />;
      case "mark":
        return <Mark key={i} run={run} />;
      case "eq":
        return (
          <code key={i} className="office-eq" aria-label={`${t.equation}: ${run.text}`}>
            {run.text}
          </code>
        );
      case "note":
        return <span key={i}>{note?.(run.n ?? 0)}</span>;
      default:
        return null;
    }
  });
}

function Para({ block, base }: { block: Paragraph; base: Base }) {
  const Tag = (block.level ? `h${Math.min(6, block.level)}` : "p") as "p";
  const size = (block.size ?? base.size) * PT;
  const style: CSSProperties = {
    textAlign: block.align,
    marginLeft: block.ml || undefined,
    textIndent: block.list ? undefined : block.indent || undefined,
    marginTop: block.before,
    marginBottom: block.after,
    lineHeight: block.line ? block.line * 1.25 : undefined,
    fontSize: size,
    minHeight: "1.25em",
  };
  const hang = block.list ? Math.max(-(block.indent ?? 0), size * 1.6) : 0;
  if (block.list) style.paddingLeft = block.indent && block.indent < 0 ? 0 : hang;
  return (
    <Tag style={style}>
      {block.list && (
        <span className="office-label" style={{ minWidth: hang, marginLeft: -hang }}>
          {block.list}
        </span>
      )}
      {inline(block.runs, base, (n) => (
        <sup>
          <a className="office-noteref" href={`#${base.id}-note-${n}`} aria-label={t.footnote(n)} onClick={(e) => jump(e, `${base.id}-note-${n}`)}>
            {n}
          </a>
        </sup>
      ))}
    </Tag>
  );
}

/** Goes to a note without changing the address, which is the router's. */
function jump(event: { preventDefault: () => void }, id: string) {
  event.preventDefault();
  document.getElementById(id)?.scrollIntoView({ block: "center" });
}

function TableBlock({ table, base }: { table: Table; base: Base }) {
  const total = table.widths.reduce((sum, w) => sum + w, 0);
  return (
    <div className="office-table">
      <table className={table.borderless ? "borderless" : undefined} style={{ width: total || "100%", maxWidth: "100%", marginInline: table.align === "center" ? "auto" : undefined }}>
        {total > 0 && (
          <colgroup>
            {table.widths.map((w, i) => (
              <col key={i} style={{ width: `${(w / total) * 100}%` }} />
            ))}
          </colgroup>
        )}
        <tbody>
          {table.rows.map((row, r) => (
            <tr key={r}>
              {row.cells.map((cell, c) => {
                const CellTag = row.header ? "th" : "td";
                return (
                  <CellTag
                    key={c}
                    colSpan={cell.colspan}
                    rowSpan={cell.rowspan}
                    style={{ backgroundColor: cell.bg ?? undefined, verticalAlign: cell.valign ?? undefined }}
                  >
                    <Blocks blocks={cell.blocks} base={base} />
                  </CellTag>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Blocks({ blocks, base }: { blocks: Block[]; base: Base }) {
  return (
    <>
      {blocks.map((block, i) =>
        block.t === "p" ? <Para key={i} block={block} base={base} /> : block.t === "table" ? <TableBlock key={i} table={block} base={base} /> : null,
      )}
    </>
  );
}

interface Page {
  section: Section;
  header: Block[];
  footer: Block[];
  blocks: Block[];
}

/** The sections cut where the file says a new page starts. */
export function pages(sections: Section[]): Page[] {
  const out: Page[] = [];
  let header: Block[] = [];
  let footer: Block[] = [];
  for (const section of sections) {
    header = section.header ?? header;
    footer = section.footer ?? footer;
    let blocks: Block[] = [];
    const close = () => {
      if (blocks.length) out.push({ section, header, footer, blocks });
      blocks = [];
    };
    for (const block of section.blocks) {
      if (block.t === "break") close();
      else blocks.push(block);
    }
    close();
  }
  return out;
}

export default function DocView({ model }: { model: DocModel }) {
  const id = useId();
  const base: Base = { font: model.font, east: model.east, size: model.size, id };
  const shown = useMemo(() => pages(model.sections), [model]);
  const last = shown.length - 1;
  return (
    <div className="office-doc" tabIndex={0} role="document" aria-label={t.document}>
      {shown.map((page, i) => {
        const { width, height, left, right, top, bottom } = page.section.page;
        const share = (v: number) => `${(Math.min(v, width / 3) / width) * 100}%`;
        return (
          <section
            key={i}
            className="office-page"
            style={{
              maxWidth: width,
              minHeight: `min(${height}px, ${(height / width) * 100}vw)`,
              paddingInline: `${share(left)} ${share(right)}`,
              paddingTop: Math.min(top, 96),
              paddingBottom: Math.min(bottom, 96),
              fontFamily: fonts(model.font, model.east),
              fontSize: model.size * PT,
            }}
          >
            {page.header.length > 0 && (
              <header className="office-running" aria-label={t.header}>
                <Blocks blocks={page.header} base={base} />
              </header>
            )}
            <div className="office-body">
              <Blocks blocks={page.blocks} base={base} />
              {i === last && model.notes.length > 0 && (
                <section className="office-notes" aria-label={t.footnotes}>
                  {model.notes.map((note) => (
                    <div key={note.n} id={`${id}-note-${note.n}`} className="office-note-row">
                      <span>{note.n}.</span>
                      <div>
                        <Blocks blocks={note.blocks} base={base} />
                      </div>
                    </div>
                  ))}
                </section>
              )}
            </div>
            {page.footer.length > 0 && (
              <footer className="office-running" aria-label={t.footer}>
                <Blocks blocks={page.footer} base={base} />
              </footer>
            )}
          </section>
        );
      })}
    </div>
  );
}
