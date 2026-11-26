import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { api, ApiError, idPath } from "../api";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { prefixKeys, type PrefixKeys } from "./prefix";

const t = strings.terminal;
const NOTE_MS = 4000;

interface Done {
  did: "ran" | "panes" | "leave" | "confirm" | "unsupported" | "unbound";
  command: string;
  repeat: boolean;
}

// tmux's prefix keys change about never: asked once, and again only after a failure.
let known: Promise<string[]> | null = null;
const prefixes = () =>
  (known ??= api.get<{ keys: string[] }>("/api/tmux/prefix").then(
    (found) => found.keys,
    () => {
      known = null;
      return [];
    },
  ));

// Numbers asked for from a view that shows one pane: the view of the whole window, which
// opens next, shows them.
let numbersAsked = 0;
export const askNumbers = () => (numbersAsked = Date.now());
export const numbersWanted = () => {
  const wanted = Date.now() - numbersAsked < 2000;
  numbersAsked = 0;
  return wanted;
};

export interface TmuxKeys {
  keys: PrefixKeys;
  armed: boolean;
  /** The mark that says tmux waits for a key, what it answered, and its question. */
  mark: ReactNode;
}

/**
 * tmux's prefix keys for one terminal view. `pane` is the pane the keys go to now; `on` is
 * told what a key did that the view has to follow: tmux ran a command, or numbers are wanted.
 */
export function useTmuxKeys(pane: () => string | null, on: (did: "ran" | "panes") => void): TmuxKeys {
  const navigate = useNavigate();
  const [armed, setArmed] = useState(false);
  const [note, setNote] = useState("");
  const [asking, setAsking] = useState<{ pane: string; key: string; command: string } | null>(null);
  const names = useRef<string[]>([]);
  const now = useRef({ pane, on });
  now.current = { pane, on };

  useEffect(() => {
    let over = false;
    void prefixes().then((found) => !over && (names.current = found));
    return () => {
      over = true;
    };
  }, []);
  useEffect(() => {
    if (!note) return;
    const timer = setTimeout(() => setNote(""), NOTE_MS);
    return () => clearTimeout(timer);
  }, [note]);

  const keys = useMemo(() => {
    const press = (key: string, target = now.current.pane(), confirmed = false) => {
      if (!target) return;
      setNote("");
      api.post<Done>(`/api/panes/${idPath(target)}/prefix`, { key, confirmed }).then(
        (done) => {
          if (done.did === "ran") {
            if (done.repeat) made.repeat(key);
            now.current.on("ran");
          } else if (done.did === "panes") now.current.on("panes");
          else if (done.did === "leave") navigate("/sessions");
          else if (done.did === "confirm") setAsking({ pane: target, key, command: done.command });
          else setNote(done.did === "unsupported" ? t.tmuxNoScreen(done.command) : t.tmuxUnbound(key));
        },
        (e) => setNote(e instanceof ApiError ? e.message : String(e)),
      );
    };
    const made: PrefixKeys & { confirm: (asked: { pane: string; key: string }) => void } = {
      ...prefixKeys({ keys: () => names.current, press, onArmed: setArmed }),
      confirm: (asked) => press(asked.key, asked.pane, true),
    };
    return made;
  }, [navigate]);

  const mark = (
    <>
      {(armed || note) && (
        <div className="tmux-mark" data-testid="tmux-mark" role="status">
          {armed ? t.tmuxArmed : note}
        </div>
      )}
      {asking && (
        <Dialog title="tmux" onClose={() => setAsking(null)}>
          <p>{t.tmuxConfirm(asking.command)}</p>
          <div className="actions">
            <button className="btn" onClick={() => setAsking(null)}>
              {strings.common.cancel}
            </button>
            <button
              className="btn primary"
              onClick={() => {
                keys.confirm(asking);
                setAsking(null);
              }}
            >
              {t.tmuxRun}
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
  return { keys, armed, mark };
}
