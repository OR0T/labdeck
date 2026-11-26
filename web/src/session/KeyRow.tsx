import { strings } from "../strings";
import type { Arrow } from "./keys";

const t = strings.terminal;

interface Props {
  ctrl: boolean;
  onCtrl: () => void;
  /** tmux waits for the key after its prefix. */
  prefix: boolean;
  onPrefix: () => void;
  onText: (text: string) => void;
  onArrow: (arrow: Arrow) => void;
}

const ARROWS: [Arrow, string, string][] = [
  ["left", "←", t.left],
  ["down", "↓", t.down],
  ["up", "↑", t.up],
  ["right", "→", t.right],
];

/** The keys a phone keyboard does not have. */
export function KeyRow({ ctrl, onCtrl, prefix, onPrefix, onText, onArrow }: Props) {
  // preventDefault on pointer down keeps the focus (and the phone keyboard) where it was.
  const keep = { onPointerDown: (event: React.PointerEvent) => event.preventDefault() };
  return (
    <div className="keyrow">
      <button {...keep} onClick={() => onText("\x1b")}>
        Esc
      </button>
      <button {...keep} onClick={() => onText("\t")}>
        Tab
      </button>
      <button {...keep} aria-pressed={ctrl} onClick={onCtrl}>
        Ctrl
      </button>
      <button {...keep} className="word" aria-label={t.tmuxKey} title={t.tmuxKey} aria-pressed={prefix} onClick={onPrefix}>
        tmux
      </button>
      {ARROWS.map(([arrow, glyph, label]) => (
        <button {...keep} key={arrow} aria-label={label} onClick={() => onArrow(arrow)}>
          {glyph}
        </button>
      ))}
    </div>
  );
}
