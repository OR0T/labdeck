import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { later } from "../later";
import { Mishap } from "../Mishap";
import { raise } from "../notices/bus";
import { strings } from "../strings";
import type { QuickLookProps } from "./QuickLook";
import { type FileEntry } from "./types";

const QuickLook = later<QuickLookProps>(() => import("./QuickLook").then((it) => ({ default: it.QuickLook })));

/** Looks at one file over the whole screen without leaving what is being done: closed, all is as
 *  it was, and whatever had the keyboard has it again. */
export function useLook(): [(path: string) => void, React.ReactNode] {
  const [path, setPath] = useState<string | null>(null);
  const had = useRef<Element | null>(null);
  const look = useCallback((next: string) => {
    had.current = document.activeElement;
    setPath(next);
  }, []);
  useEffect(() => {
    if (path === null) return;
    return () => {
      if (had.current instanceof HTMLElement && had.current.isConnected) had.current.focus({ preventScroll: true });
    };
  }, [path]);
  if (path === null) return [look, null];
  const cut = path.lastIndexOf("/");
  const entry: FileEntry = { name: path.slice(cut + 1), kind: "file", size: 0, modified: 0, mode: 0, symlink: false, broken: false, hidden: false };
  // What is pressed in it is not for the terminal or the talk it was opened from, which React
  // would tell of it too.
  const own = (event: React.SyntheticEvent) => event.stopPropagation();
  return [
    look,
    createPortal(
      <div onMouseDown={own} onClick={own} onKeyDown={own} onTouchStart={own}>
        <Mishap
          at={path}
          onFail={() => {
            setPath(null);
            raise({ title: strings.mishap.file, text: entry.name, to: `/files?path=${encodeURIComponent(path.slice(0, cut) || "/")}` });
          }}
        >
          <QuickLook dirPath={path.slice(0, cut) || "/"} items={[entry]} index={0} onIndexChange={() => undefined} onClose={() => setPath(null)} onSaved={() => undefined} />
        </Mishap>
      </div>,
      document.body,
    ),
  ];
}
