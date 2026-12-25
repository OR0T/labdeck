// The subcircuits, modules, cells, macros or procs of a netlist or library: a list beside
// the file, a sheet on a phone. It is built by the server a step at a time.

import { useEffect, useMemo, useState } from "react";
import { strings } from "../../strings";
import { ask, type OutlineItem } from "./api";

const t = strings.textFile;
/** The most names kept, and the most drawn at once. */
const MOST = 20_000;
const DRAWN = 500;

interface Step {
  items: OutlineItem[];
  next: number;
  next_line: number;
  done: boolean;
}

export interface OutlineProps {
  path: string;
  dialect: string;
  /** The byte at the top of the view: the name it is in is marked. */
  current: number;
  onPick: (item: OutlineItem) => void;
  onClose: () => void;
}

export function Outline({ path, dialect, current, onPick, onClose }: OutlineProps) {
  const [items, setItems] = useState<OutlineItem[]>([]);
  const [done, setDone] = useState(false);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("");

  useEffect(() => {
    const stop = new AbortController();
    setItems([]);
    setDone(false);
    (async () => {
      let from = 0;
      let line = 0;
      let all: OutlineItem[] = [];
      for (;;) {
        const step = await ask<Step>("outline", path, { dialect, from, line }, stop.signal);
        all = all.concat(step.items);
        setItems(all);
        [from, line] = [step.next, step.next_line];
        if (step.done) break;
        if (all.length >= MOST) return;
      }
      setDone(true);
    })().catch((e: Error) => !stop.signal.aborted && setError(e.message));
    return () => stop.abort();
  }, [path, dialect]);

  const matching = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return needle ? items.filter((item) => item.name.toLowerCase().includes(needle)) : items;
  }, [items, filter]);

  let inside = -1;
  for (let i = 0; i < matching.length && matching[i].o <= current; i++) inside = i;

  return (
    <aside className="tx-outline" aria-label={t.outline}>
      <div className="tx-outline-head">
        <input
          className="tx-input"
          type="search"
          value={filter}
          placeholder={t.outlineFilter}
          aria-label={t.outlineFilter}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(e) => setFilter(e.target.value)}
        />
        <button type="button" className="btn tx-outline-close" aria-label={t.close} onClick={onClose}>
          ×
        </button>
      </div>
      <p className="meta num">{t.outlineCount(matching.length, items.length, done)}</p>
      {error && <p className="notice bad">{error}</p>}
      {done && !items.length && <p className="empty-note">{t.outlineNone}</p>}
      <ul>
        {matching.slice(0, DRAWN).map((item, i) => (
          <li key={item.o}>
            <button
              type="button"
              aria-current={i === inside ? "true" : undefined}
              onClick={() => {
                onPick(item);
                // A sheet over the file gets out of the way.
                if (window.innerWidth < 700) onClose();
              }}
            >
              <span className="tx-outline-kind">{item.kind}</span>
              <span className="tx-outline-name num">{item.name}</span>
              <span className="meta num">{item.line.toLocaleString()}</span>
            </button>
          </li>
        ))}
      </ul>
      {matching.length > DRAWN && <p className="meta">{t.outlineMore(matching.length - DRAWN)}</p>}
    </aside>
  );
}
