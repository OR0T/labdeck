import { useEffect, useRef, useState, type PointerEvent } from "react";
import { useSearchParams } from "react-router-dom";
import { useEvents } from "../events-context";
import { readPref, removePref, writePref } from "../prefs";
import { nameNow } from "../session/renamed";
import { chosen, SessionPanel, type Target } from "../session/SessionPanel";
import { strings } from "../strings";
import "./split.css";

const MIN_COLUMN_PX = 320;
const DIVIDER_PX = 9;

/** The second column's target as it is kept in the address: session:window:pane:view. */
export function parseBeside(text: string | null): Target | null {
  if (!text) return null;
  const [session, window, pane, view] = text.split(":");
  return session ? { session, window: window || null, pane: pane || null, view: view || null } : null;
}

export function formatBeside(target: Target): string {
  return [target.session, target.window ?? "", target.pane ?? "", target.view ?? ""].join(":").replace(/:+$/, "");
}

/** One session, or two side by side with a divider that can be dragged. */
export function Split({ target, onChange }: { target: Target; onChange: (next: Target) => void }) {
  const [params, setParams] = useSearchParams();
  const { snapshot } = useEvents();
  const frame = useRef<HTMLDivElement>(null);
  const [ratio, setRatio] = useState(() => readPref("split.ratio", 0.5));
  const [width, setWidth] = useState(0);
  const asked = parseBeside(params.get("r"));
  const beside = asked && { ...asked, session: nameNow(snapshot, asked.session) };

  function setBeside(next: Target | null) {
    const query = new URLSearchParams(params);
    if (next) {
      query.set("r", formatBeside(next));
    } else {
      query.delete("r");
      removePref("split.beside");
    }
    setParams(query, { replace: true });
  }

  // Coming back to the sessions brings back the second column that was open.
  useEffect(() => {
    const saved = readPref("split.beside", "");
    if (saved && !params.has("r")) {
      const query = new URLSearchParams(params);
      query.set("r", saved);
      setParams(query, { replace: true });
    }
    // Only when the split first appears; later changes come from the user.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Remembered however it was opened: from the sidebar, a menu, or a link.
  const besideText = params.get("r");
  useEffect(() => {
    if (besideText) writePref("split.beside", besideText);
  }, [besideText]);

  useEffect(() => {
    const el = frame.current!;
    const observer = new ResizeObserver(() => setWidth(el.clientWidth));
    observer.observe(el);
    setWidth(el.clientWidth);
    return () => observer.disconnect();
  }, []);

  if (!beside) {
    return (
      <div className="split" ref={frame}>
        <div className="split-column">
          <SessionPanel target={target} onChange={onChange} onOpenBeside={setBeside} tabs />
        </div>
      </div>
    );
  }

  const room = Math.max(0, width - DIVIDER_PX);
  const left = Math.round(Math.min(Math.max(ratio * room, MIN_COLUMN_PX), Math.max(MIN_COLUMN_PX, room - MIN_COLUMN_PX)));

  function drag(event: PointerEvent<HTMLDivElement>) {
    if (!event.currentTarget.hasPointerCapture(event.pointerId) || room <= 0) return;
    const x = event.clientX - frame.current!.getBoundingClientRect().left;
    setRatio(Math.min(1, Math.max(0, x / room)));
  }

  // Two views cannot both set the size of one tmux window; the first column keeps that right.
  const first = chosen(snapshot, target);
  const other = chosen(snapshot, beside);
  const native = Boolean(first && other && first.window.id === other.window.id && first.view === "term");

  return (
    <div className="split" ref={frame}>
      <div className="split-column" style={{ flex: "none", width: left }}>
        <SessionPanel target={target} onChange={onChange} onOpenBeside={setBeside} tabs />
      </div>
      <div
        className="split-divider"
        role="separator"
        aria-orientation="vertical"
        aria-label={strings.session.divider}
        aria-valuenow={room > 0 ? Math.round((left / room) * 100) : 50}
        tabIndex={0}
        onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
        onPointerMove={drag}
        onPointerUp={() => writePref("split.ratio", room > 0 ? left / room : 0.5)}
        onKeyDown={(event) => {
          const step = event.key === "ArrowLeft" ? -0.02 : event.key === "ArrowRight" ? 0.02 : 0;
          if (!step || room <= 0) return;
          const next = Math.min(1, Math.max(0, left / room + step));
          setRatio(next);
          writePref("split.ratio", next);
        }}
      />
      <div className="split-column">
        <SessionPanel target={beside} onChange={setBeside} beside={{ onClose: () => setBeside(null), native }} />
      </div>
    </div>
  );
}
