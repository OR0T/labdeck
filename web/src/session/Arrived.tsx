import { useEffect, useRef, useState } from "react";
import type { Terminal } from "@xterm/xterm";
import { keyed } from "../api";
import { baseName, contentUrl, isImageName } from "../files/format";
import { strings } from "../strings";
import { handedOver, MOST_ROWS } from "./handed";
import type { NamedFile } from "./links";

const t = strings.terminal;
const LOOK_MS = 300;
/** What is on the screen this soon after it was drawn anew was there before. */
const OLD_MS = 1500;
const STAY_MS = 8000;
const LARGEST = 30 * 1024 * 1024;

/** Tells of each picture handed over while the terminal is watched, once: a line scrolled back to,
 *  or drawn again, is not a new one, but the same name with another picture in it is. */
export function watchHanded(term: Terminal, ask: (names: string[]) => Promise<NamedFile[]>, came: (file: NamedFile) => void) {
  const known = new Map<string, number>();
  let before = new Set<string>();
  let oldUntil = Date.now() + OLD_MS;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = () => {
    timer = undefined;
    const now = new Map<string, string[]>();
    const buffer = term.buffer.active;
    const row = (y: number) => (y < term.rows ? (buffer.getLine(buffer.baseY + y)?.translateToString(true) ?? "") : "");
    for (let y = 0; y < term.rows; y++) {
      if (!row(y).includes("› [")) continue;
      const paths = handedOver(Array.from({ length: MOST_ROWS }, (_, more) => row(y + more)))?.paths.filter(isImageName);
      if (paths?.length) now.set(paths[0], paths);
    }
    const fresh = [...now].filter(([first]) => !before.has(first)).map(([, paths]) => paths);
    before = new Set(now.keys());
    if (!fresh.length) return;
    const old = Date.now() < oldUntil;
    ask(fresh.flat().slice(0, 64)).then(
      (files) => {
        for (const paths of fresh) {
          const file = files.find(({ name }) => paths.includes(name));
          if (!file) continue;
          const changed = known.get(file.path) !== file.modified;
          known.set(file.path, file.modified);
          if (changed && !old && file.size <= LARGEST) came(file);
        }
      },
      () => undefined,
    );
  };
  const written = term.onWriteParsed(() => {
    timer ??= setTimeout(look, LOOK_MS);
  });
  return {
    reset() {
      oldUntil = Date.now() + OLD_MS;
      before = new Set();
    },
    dispose() {
      clearTimeout(timer);
      written.dispose();
    },
  };
}

/** A picture just handed over, small in the terminal's corner for a while: pressed, it is looked at. */
export function Arrived({ file, watched, onOpen, onClose }: { file: NamedFile; watched: boolean; onOpen: () => void; onClose: () => void }) {
  const [held, setHeld] = useState(false);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    if (held || !watched) return;
    const timer = setTimeout(() => close.current(), STAY_MS);
    return () => clearTimeout(timer);
  }, [held, watched, file]);
  const name = baseName(file.path);
  return (
    // The keyboard stays with the terminal.
    <div className="term-arrived" onMouseDown={(event) => event.preventDefault()} onPointerEnter={() => setHeld(true)} onPointerLeave={() => setHeld(false)}>
      <button type="button" className="term-arrived-open" aria-label={t.arrived(name)} title={file.path} onClick={onOpen}>
        <img src={`${keyed(contentUrl(file.path))}&at=${file.modified}`} alt="" onError={onClose} />
        <span className="ellipsis">{name}</span>
      </button>
      <button type="button" className="term-arrived-close" aria-label={t.arrivedClose} title={t.arrivedClose} onClick={onClose}>
        ×
      </button>
    </div>
  );
}
