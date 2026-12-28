import { useContext, useEffect, useState, type ReactNode } from "react";
import { api, idPath } from "../../api";
import { useLook } from "../../files/look";
import { named, type NamedFile } from "../links";
import { PaneContext } from "./Picture";

const AT_ONCE = 64;
/** The names of one moment are asked about together, and each once: an answer names many. */
const asked = new Map<string, Promise<string | null>>();
let waiting: { pane: string; name: string; tell: (path: string | null) => void }[] = [];

function pathOf(pane: string, name: string): Promise<string | null> {
  const key = `${pane}\n${name}`;
  const before = asked.get(key);
  if (before) return before;
  if (asked.size > 2000) asked.clear();
  if (!waiting.length) setTimeout(askAll);
  const path = new Promise<string | null>((tell) => waiting.push({ pane, name, tell }));
  asked.set(key, path);
  // One that is not there now may be written yet.
  void path.then((found) => found ?? asked.delete(key));
  return path;
}

function askAll() {
  const all = waiting;
  waiting = [];
  for (const pane of new Set(all.map((one) => one.pane))) {
    const here = all.filter((one) => one.pane === pane);
    for (let at = 0; at < here.length; at += AT_ONCE) {
      const some = here.slice(at, at + AT_ONCE);
      const files = api.post<NamedFile[]>(`/api/panes/${idPath(pane)}/files`, { names: some.map((one) => one.name) }).catch((): NamedFile[] => []);
      void files.then((found) => some.forEach((one) => one.tell(found.find((file) => file.name === one.name)?.path ?? null)));
    }
  }
}

/** The one file that words name, if that is all they do. */
export function fileIn(words: string): string | null {
  const only = named(words);
  return only.length === 1 && only[0].kind === "file" && only[0].from === 0 ? only[0].text : null;
}

/** Words of an answer that name a file, which is then looked at over the talk. They stay words
 *  where there is no such file. */
export function FileName({ file, children }: { file: string | null; children: ReactNode }) {
  const pane = useContext(PaneContext);
  const [path, setPath] = useState<string | null>(null);
  const [look, looking] = useLook();
  useEffect(() => {
    setPath(null);
    if (!pane || !file) return;
    let gone = false;
    void pathOf(pane, file).then((found) => gone || setPath(found));
    return () => {
      gone = true;
    };
  }, [pane, file]);
  if (!path) return children;
  return (
    <>
      <button type="button" className="file-name" title={path} onClick={() => look(path)}>
        {children}
      </button>
      {looking}
    </>
  );
}
