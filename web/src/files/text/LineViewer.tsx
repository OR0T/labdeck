// A text file read by the line, of any size: opens at its end or its start, follows, finds,
// counts and jumps between errors and warnings, and goes to a line.

import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { readPref, writePref } from "../../prefs";
import { strings } from "../../strings";
import { fileSize } from "../format";
import { ansiRuns, stripAnsi } from "./ansi";
import { ask, matchParams, type Counts, type Line, type Matching, type Opened, type OutlineItem, type Page } from "./api";
import { highlightLine } from "./highlight";
import { Lines, type Target } from "./Lines";
import { Outline } from "./Outline";
import { severityOf } from "./severity";
import { append, atEnd, atStart, empty, KEPT, prepend, rewritten, type Held } from "./window";
import { useSeen } from "../../shell/seen";

const t = strings.textFile;
const FOLLOW_EVERY = 1000;
const SLIDE_PAUSE = 120;

type Level = "issue" | "error" | "warning";

export interface LineViewerProps {
  path: string;
  opened: Opened;
  /** A log opens at its end; other files at their start. */
  start: "start" | "end";
  /** A byte of the line to open at, instead of an end. */
  at?: number;
  /** Draws a line's text in place of the usual colours. */
  render?: (line: Line) => ReactNode;
  header?: ReactNode;
  onPick?: (line: Line) => void;
  onEdit?: () => void;
  extra?: ReactNode;
}

interface Jsonish {
  scanned: number;
  size: number;
  total: number | null;
  offset: number | null;
  number: number | null;
}

const percent = (part: number, whole: number) => Math.min(99, Math.floor((part / Math.max(1, whole)) * 100));

export function LineViewer({ path, opened, start, at: place, render, header, onPick, onEdit, extra }: LineViewerProps) {
  const isLog = opened.kind === "log" || opened.kind === "text";
  const [held, setHeld] = useState<Held>(empty);
  const [ready, setReady] = useState(false);
  const [size, setSize] = useState(opened.size);
  const [total, setTotal] = useState<number | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [wrap, setWrap] = useState(() => readPref("text-wrap", !render));
  const [colours, setColours] = useState(() => readPref("text-colours", true));
  const [follow, setFollow] = useState(start === "end" && !opened.gz);
  const [filter, setFilter] = useState<Matching | null>(null);
  const [level, setLevel] = useState<Level>("issue");
  const [query, setQuery] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [found, setFound] = useState<{ count: number; done: boolean; q: string } | null>(null);
  const [counts, setCounts] = useState<{ errors: number; warnings: number; next: number; done: boolean } | null>(null);
  const [target, setTarget] = useState<Target | null>(null);
  const [hit, setHit] = useState<Line | null>(null);
  const [busy, setBusy] = useState("");
  const [lineNo, setLineNo] = useState("");
  const [at, setAt] = useState(0);
  const [viewBottom, setViewBottom] = useState(false);
  const [outline, setOutline] = useState(() => typeof window !== "undefined" && window.innerWidth >= 900);

  const now = useRef(held);
  now.current = held;
  const top = useRef<Line | null>(null);
  const atBottom = useRef(start === "end");
  /** Changes whenever what is shown is replaced, so that late answers are dropped. */
  const generation = useRef(0);
  const loading = useRef(false);
  const reading = useRef<AbortController | null>(null);
  const sliding = useRef<number | undefined>(undefined);
  const root = useRef<HTMLDivElement>(null);
  const work = useRef<AbortController | null>(null);
  const ticks = useRef(0);
  const counted = useRef({ errors: 0, warnings: 0, next: 0, id: "" });
  const findBox = useRef<HTMLInputElement>(null);

  const lines = useCallback(
    (params: Record<string, string | number | boolean>, match: Matching | null, signal?: AbortSignal) =>
      ask<Page>("lines", path, { ...matchParams(match), ...params }, signal),
    [path],
  );

  const show = useCallback((window: Held, page: Page) => {
    now.current = window;
    setHeld(window);
    setSize(page.size);
  }, []);

  const aim = (o: number) => setTarget({ o, tick: ++ticks.current });

  /** The file is another than the one read: says so and forgets what was counted in the old one. */
  const anew = useCallback(
    (id: string) => {
      opened.id = id;
      setNote(t.anew);
      counted.current = { errors: 0, warnings: 0, next: 0, id: "" };
      setCounts(null);
      setTotal(null);
      setHit(null);
    },
    [opened],
  );

  /** Gives up what is on its way, and a move of the slider not yet read. */
  const giveUp = () => {
    clearTimeout(sliding.current);
    reading.current?.abort();
    generation.current++;
    loading.current = false;
  };

  /** Replaces what is held with the lines at the file's start, its end or around a place.
   *  Answers whether it did: a later read, or a failure, leaves what was there. */
  const load = useCallback(
    async (where: "start" | "end" | number, match: Matching | null) => {
      giveUp();
      const mine = generation.current;
      const { signal } = (reading.current = new AbortController());
      loading.current = true;
      setError("");
      try {
        const back = where === "end";
        let page = await lines(back ? { at: "end", back: true } : where === "start" ? { at: 0 } : { at: where, snap: true }, match, signal);
        if (mine !== generation.current) return false;
        if (page.id !== opened.id && !opened.gz) anew(page.id);
        let window = back ? atEnd(page, page.size) : atStart(page);
        if (typeof where === "number") window = { ...window, from: page.lines[0]?.o ?? where };
        // A filtered walk may stop before it has found a screenful.
        while (window.lines.length < 100 && !page.done) {
          page = await lines(back ? { at: page.next, back: true } : { at: page.next }, match, signal);
          if (mine !== generation.current) return false;
          window = back ? prepend(window, page) : append(window, page);
          show(window, page);
        }
        if (typeof where === "number" && window.from > 0) {
          const before = await lines({ at: window.from, back: true, max: 200 }, match, signal);
          if (mine !== generation.current) return false;
          window = prepend(window, before);
        }
        atBottom.current = back;
        show(window, page);
        setReady(true);
        return true;
      } catch (e) {
        if (mine === generation.current) setError((e as Error).message);
        return false;
      } finally {
        if (mine === generation.current) loading.current = false;
      }
    },
    [lines, show, anew, opened],
  );

  useEffect(() => {
    void load(place ?? start, null).then((done) => {
      if (!done || place === undefined) return;
      const line = now.current.lines.find((l) => l.e > place);
      setHit(line ?? null);
      if (line) aim(line.o);
    });
    return () => {
      giveUp();
      work.current?.abort();
    };
  }, [load, start, place]);

  const need = useCallback(
    (side: "before" | "after") => {
      const window = now.current;
      if (loading.current || !window.lines.length) return;
      if (side === "before" ? window.from <= 0 : window.to >= size) return;
      const mine = generation.current;
      loading.current = true;
      lines(side === "before" ? { at: window.from, back: true } : { at: window.to }, filter)
        .then((page) => {
          if (mine !== generation.current) return;
          // Lines of a new file do not go onto the old one's.
          if (page.id !== opened.id && !opened.gz) {
            anew(page.id);
            return void load(start, filter);
          }
          show(side === "before" ? prepend(now.current, page) : append(now.current, page), page);
        })
        .catch((e: Error) => mine === generation.current && setError(e.message))
        .finally(() => {
          if (mine === generation.current) loading.current = false;
        });
    },
    [lines, filter, size, show, anew, load, start, opened],
  );

  // Follow: the last line is read again, with what came after it.
  const seen = useSeen();
  const missed = useRef(false);
  /** What following said when it failed last: gone again with the first answer. */
  const failed = useRef("");
  useEffect(() => {
    if (!follow || !ready) return;
    if (!seen) {
      missed.current = true;
      return;
    }
    const read = async () => {
      const window = now.current;
      // Not while nobody sees it: a tab in the back, or a screen that is not shown.
      if (loading.current || document.hidden || root.current?.offsetParent === null) return;
      // Reading far above: what is held stays.
      if (!atBottom.current && window.lines.length >= KEPT) return;
      const mine = generation.current;
      const last = window.lines[window.lines.length - 1];
      // Only when the window reaches the file's end as last seen.
      if (last && last.e < size && window.to < size) return;
      loading.current = true;
      try {
        const again = !filter && last;
        const page = await lines({ at: again ? last.o : window.to }, filter);
        if (mine !== generation.current) return;
        setError((shown) => (shown === failed.current ? "" : shown));
        if (page.id !== opened.id && !opened.gz) setNote(t.anew);
        if (page.size < size || page.id !== opened.id || (again && rewritten(last, page))) {
          anew(page.id);
          loading.current = false;
          await load("end", filter);
        } else if (page.size !== size || page.next > window.to) {
          show(append(window, page), page);
        }
      } catch (e) {
        failed.current = (e as Error).message;
        if (mine === generation.current) setError(failed.current);
      } finally {
        if (mine === generation.current) loading.current = false;
      }
    };
    const timer = setInterval(read, FOLLOW_EVERY);
    // Seen again, it asks at once.
    if (missed.current) {
      missed.current = false;
      void read();
    }
    return () => clearInterval(timer);
  }, [seen, follow, ready, size, filter, lines, load, show, anew, opened]);

  // The line index, a step at a time, for the numbers and the total.
  useEffect(() => {
    if (!ready) return;
    const stop = new AbortController();
    (async () => {
      for (;;) {
        const step = await ask<Jsonish>("index", path, {}, stop.signal);
        if (step.total !== null) {
          setTotal(step.total);
          break;
        }
      }
      // Lines that came before the index reached them get their numbers now.
      const window = now.current;
      if (window.lines.length && window.lines[0].n === undefined) {
        const step = await ask<Jsonish>("index", path, { at: window.lines[0].o }, stop.signal);
        if (step.number === null) return;
        setHeld((held) => ({
          ...held,
          lines: filter ? held.lines : held.lines.map((line, i) => ({ ...line, n: line.n ?? step.number! + 1 + i })),
        }));
      }
    })().catch(() => undefined);
    return () => stop.abort();
  }, [path, ready, size, filter]);

  // Errors and warnings, counted on from where the count stopped.
  useEffect(() => {
    if (!isLog || !ready) return;
    const stop = new AbortController();
    if (counted.current.id !== opened.id || counted.current.next > size) {
      counted.current = { errors: 0, warnings: 0, next: 0, id: opened.id };
    }
    (async () => {
      for (;;) {
        const step = await ask<Counts>("count", path, { match: "issue", from: counted.current.next }, stop.signal);
        const sum = counted.current;
        sum.errors += step.errors - step.open_errors;
        sum.warnings += step.warnings - step.open_warnings;
        sum.next = step.next;
        setCounts({ errors: sum.errors + step.open_errors, warnings: sum.warnings + step.open_warnings, next: step.next, done: step.done });
        if (step.done) break;
      }
    })().catch(() => undefined);
    return () => stop.abort();
  }, [path, isLog, ready, size, opened.id]);

  const searching: Matching | null = query ? { match: "text", q: query, case: matchCase } : null;
  const wanted: Matching | null = searching ?? (isLog ? { match: level } : null);

  const stopWork = () => {
    work.current?.abort();
    work.current = null;
    setBusy("");
  };

  /** A change of what is looked for ends the walk for the old one. */
  useEffect(() => {
    stopWork();
    setFound(null);
    setNote("");
  }, [query, matchCase, level]);

  async function countMatches(match: Matching, signal: AbortSignal) {
    let from = 0;
    let count = 0;
    for (;;) {
      const step = await ask<Counts>("count", path, { ...matchParams(match), from }, signal);
      count += step.matches - step.open_matches;
      setFound({ count: count + step.open_matches, done: step.done, q: match.q! });
      from = step.next;
      if (step.done) return;
    }
  }

  async function find(direction: "next" | "previous") {
    if (!wanted) return;
    stopWork();
    const stop = new AbortController();
    work.current = stop;
    setNote("");
    setFollow(false);
    const back = direction === "previous";
    const from = hit ?? top.current;
    let place = from ? (back || !hit ? from.o : from.e) : 0;
    // Past the last one the walk goes round, once.
    let round = false;
    try {
      for (;;) {
        const page = await lines(back ? { at: place, back: true, max: 1 } : { at: place, max: 1 }, wanted, stop.signal);
        const line = page.lines[back ? page.lines.length - 1 : 0];
        if (line) {
          setHit(line);
          if (!now.current.lines.some((l) => l.o === line.o)) await load(line.o, filter);
          aim(line.o);
          if (round) setNote(back ? t.fromEnd : t.fromStart);
          break;
        }
        if (page.done) {
          if (round) {
            setNote(t.notFound);
            break;
          }
          round = true;
          place = back ? page.size : 0;
          continue;
        }
        place = page.next;
        setBusy(t.searching(percent(back ? page.size - place : place, page.size)));
      }
      setBusy("");
      if (searching && found?.q !== query) await countMatches(searching, stop.signal);
    } catch (e) {
      if (!stop.signal.aborted) setError((e as Error).message);
    }
  }

  async function goToLine(event: FormEvent) {
    event.preventDefault();
    const line = Number.parseInt(lineNo.replace(/[,\s]/g, ""), 10);
    if (!(line >= 1)) return;
    stopWork();
    const stop = new AbortController();
    work.current = stop;
    setFollow(false);
    try {
      for (;;) {
        const step = await ask<Jsonish>("index", path, { line }, stop.signal);
        if (step.offset !== null) {
          setFilter(null);
          await load(step.offset, null);
          setHit(now.current.lines.find((l) => l.o === step.offset) ?? null);
          aim(step.offset);
          break;
        }
        if (step.total !== null) break;
        setBusy(t.searching(percent(step.scanned, step.size)));
      }
      setBusy("");
    } catch (e) {
      if (!stop.signal.aborted) setError((e as Error).message);
    }
  }

  async function jump(o: number) {
    setFollow(false);
    setFilter(null);
    await load(o, null);
    setHit(now.current.lines.find((l) => l.o === o) ?? null);
    aim(o);
  }

  function toggleFilter() {
    applyFilter(filter ? null : wanted);
  }

  function applyFilter(next: Matching | null) {
    setFilter(next);
    setHit(null);
    void load(next || start === "end" ? "end" : "start", next);
  }

  function goEnd(which: "start" | "end") {
    setHit(null);
    if (which === "start") setFollow(false);
    void load(which, filter).then(() => aim(now.current.lines[which === "start" ? 0 : now.current.lines.length - 1]?.o ?? 0));
  }

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // A window behind, put away or on another desktop leaves the key to the one in front.
      const win = root.current?.closest<HTMLElement>(".win");
      if (e.defaultPrevented || (win && (win.hidden || win.dataset.front !== "true"))) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        findBox.current?.focus();
        findBox.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const view = useCallback((line: Line, bottom: boolean) => {
    top.current = line;
    atBottom.current = bottom;
    setViewBottom(bottom);
    setAt(line.o);
  }, []);

  const needle = found?.q ?? "";
  const draw = useCallback(
    (line: Line): ReactNode => {
      if (render) return render(line);
      if (opened.kind === "netlist") {
        return highlightLine(stripAnsi(line.t), opened.dialect ?? "").map((token, i) =>
          token.kind === "plain" ? token.text : <span key={i} className={`tok-${token.kind}`}>{token.text}</span>,
        );
      }
      if (!colours) return stripAnsi(line.t);
      return ansiRuns(line.t).map((run, i) => (run.style ? <span key={i} className={run.style}>{run.text}</span> : run.text));
    },
    [render, opened.kind, opened.dialect, colours, needle],
  );

  const rowClass = useMemo(
    () => (line: Line) => {
      const severity = isLog ? severityOf(stripAnsi(line.t)) : null;
      return [severity ? `tx-${severity}` : "", hit?.o === line.o ? "tx-hit" : ""].join(" ");
    },
    [isLog, hit],
  );

  const chip = (which: "error" | "warning", label: string, count: number) => (
    <button
      type="button"
      className={`btn tx-chip tx-chip-${which}`}
      aria-pressed={level === which && !query}
      onClick={() => {
        const next = level === which ? "issue" : which;
        setLevel(next);
        setHit(null);
        // Lines already filtered by level follow the choice.
        if (filter && !query) applyFilter({ match: next });
      }}
    >
      {label} <span className="num">{count.toLocaleString()}</span>
      {counts && !counts.done ? "+" : ""}
    </button>
  );
  const toggle = (label: string, pressed: boolean, set: (on: boolean) => void, pref?: string) => (
    <button
      type="button"
      className="btn"
      aria-pressed={pressed}
      onClick={() => {
        set(!pressed);
        if (pref) writePref(pref, !pressed);
      }}
    >
      {label}
    </button>
  );
  const listed = opened.kind === "netlist";
  // The slider marks the first line in view, but stands at its end when the file's end shows.
  const endShows = viewBottom && at > 0 && Math.max(held.to, held.lines[held.lines.length - 1]?.e ?? 0) >= size;

  return (
    <div className="tx" ref={root}>
      <div className="fileview-tools tx-tools">
        <span className="num meta">
          {fileSize(size)}
          {total !== null && ` · ${t.lines(total)}`}
          {opened.gz && ` · ${t.packed}`}
        </span>
        {extra}
        <span className="spacer" />
        {listed && toggle(t.outline, outline, setOutline)}
        {!opened.gz &&
          toggle(strings.textFile.follow, follow, (on) => {
            setFollow(on);
            if (on) goEnd("end");
          })}
        <button type="button" className="btn" onClick={() => goEnd("start")}>
          {t.top}
        </button>
        <button type="button" className="btn" onClick={() => goEnd("end")}>
          {t.bottom}
        </button>
        {!render && toggle(strings.files.wrap, wrap, setWrap, "text-wrap")}
        {!render && opened.kind !== "netlist" && toggle(t.colours, colours, setColours, "text-colours")}
        {onEdit && (
          <button type="button" className="btn" onClick={onEdit}>
            {strings.files.edit}
          </button>
        )}
        <button
          type="button"
          className="btn"
          onClick={() => {
            counted.current = { errors: 0, warnings: 0, next: 0, id: "" };
            setHit(null);
            void load(start, filter);
          }}
        >
          {strings.files.refresh}
        </button>
      </div>

      <div className="fileview-tools tx-tools tx-findbar">
        <input
          ref={findBox}
          className="tx-input tx-find"
          type="search"
          value={query}
          maxLength={200}
          placeholder={t.findPlaceholder}
          aria-label={t.find}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
            // While only matching lines are shown, a new word changes which.
            if (filter && filter.q !== searching?.q) applyFilter(wanted);
            else void find(e.shiftKey ? "previous" : "next");
          }}
        />
        <button type="button" className="btn" disabled={!wanted} aria-label={t.previous} title={t.previous} onClick={() => void find("previous")}>
          ↑
        </button>
        <button type="button" className="btn" disabled={!wanted} aria-label={t.next} title={t.next} onClick={() => void find("next")}>
          ↓
        </button>
        {found && <span className="meta num">{t.matches(found.count, found.done)}</span>}
        {isLog && counts && (
          <>
            {chip("error", t.errors, counts.errors)}
            {chip("warning", t.warnings, counts.warnings)}
          </>
        )}
        <button type="button" className="btn" disabled={!wanted && !filter} aria-pressed={filter !== null} onClick={toggleFilter}>
          {t.onlyThese}
        </button>
        <button type="button" className="btn" aria-pressed={matchCase} aria-label={t.matchCase} title={t.matchCase} onClick={() => setMatchCase(!matchCase)}>
          Aa
        </button>
        <form className="tx-goto" onSubmit={(e) => void goToLine(e)}>
          <input
            className="tx-input tx-line"
            inputMode="numeric"
            value={lineNo}
            placeholder={t.goToLine}
            aria-label={t.goToLine}
            onChange={(e) => setLineNo(e.target.value)}
          />
          <button type="submit" className="btn">
            {t.go}
          </button>
        </form>
        <span className="meta" role="status">
          {busy || note}
        </span>
        {busy && (
          <button type="button" className="btn" onClick={stopWork}>
            {t.stop}
          </button>
        )}
      </div>

      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {opened.cut && <div className="notice">{t.packedCut}</div>}

      <div className="tx-body">
        {ready && held.lines.length === 0 ? (
          <p className="empty-note tx-fill">{filter ? t.nothingMatches : t.empty}</p>
        ) : ready ? (
          <Lines
            lines={held.lines}
            wrap={wrap && !render}
            // Only a window that reaches the file's end may keep to it; one in the middle
            // would run down to the end as more of it came.
            stick={(follow || start === "end") && (held.lines[held.lines.length - 1]?.e ?? 0) >= size}
            target={target}
            render={draw}
            rowClass={rowClass}
            header={header}
            onNeed={need}
            onView={view}
            onPick={onPick}
          />
        ) : (
          <p className="empty-note tx-fill">{strings.loading}</p>
        )}
        <input
          className="tx-position"
          type="range"
          min={0}
          max={1000}
          value={endShows ? 1000 : size ? Math.round((at / size) * 1000) : 0}
          aria-label={t.position}
          onChange={(e) => {
            const place = Math.floor((Number(e.target.value) / 1000) * size);
            setAt(place);
            setViewBottom(false);
            setFollow(false);
            setHit(null);
            // A drag makes many moves: the one it rests on is read.
            giveUp();
            sliding.current = window.setTimeout(() => {
              void load(place, filter).then((done) => {
                if (!done) return;
                const lines = now.current.lines;
                // Past the last line (the slider at its end) is the last line.
                aim((lines.find((l) => l.e > place) ?? lines[lines.length - 1])?.o ?? 0);
              });
            }, SLIDE_PAUSE);
          }}
        />
        {listed && outline && (
          <Outline path={path} dialect={opened.dialect ?? ""} current={at} onPick={(item: OutlineItem) => void jump(item.o)} onClose={() => setOutline(false)} />
        )}
      </div>
    </div>
  );
}
