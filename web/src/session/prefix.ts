// tmux's prefix keys in the browser: the name tmux gives a key press, and the short state
// between the prefix and the key that follows it.

export interface KeyLike {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

const NAMED: Record<string, string> = {
  ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Enter: "Enter", Tab: "Tab", Escape: "Escape", " ": "Space",
  Backspace: "BSpace", Delete: "DC", Insert: "IC", Home: "Home", End: "End", PageUp: "PPage", PageDown: "NPage",
};

/** What is printed on a letter or digit key, whatever the layout or Option types with it. */
const printed = (code: string) => /^(Key[A-Z]|Digit\d)$/.exec(code)?.[0].slice(-1).toLowerCase() ?? "";

/** The name tmux has for a key press, as its key tables print it; null for no key at all. */
export function tmuxKey(event: KeyLike): string | null {
  const mods = `${event.ctrlKey ? "C-" : ""}${event.altKey ? "M-" : ""}`;
  const named = NAMED[event.key] ?? (/^F\d{1,2}$/.test(event.key) ? event.key : "");
  if (named) return `${mods}${event.shiftKey ? "S-" : ""}${named}`;
  if ([...event.key].length !== 1) return null;
  const base = printed(event.code);
  if (mods) return `${mods}${base || event.key.toLowerCase()}`;
  // Without a modifier the character is the key, unless the layout types another script.
  if (event.key.charCodeAt(0) > 0x7f && base) return event.shiftKey ? base.toUpperCase() : base;
  return event.key;
}

export interface PrefixHost {
  /** The prefix keys, as tmux names them. */
  keys(): string[];
  /** The key that followed a prefix. */
  press(name: string): void;
  onArmed(armed: boolean): void;
}

export interface PrefixKeys {
  /** Offers a key; true when it was taken and must not be typed. */
  key(name: string): boolean;
  /** The prefix from a button: arms, or calls it off when armed. */
  arm(): void;
  armed(): boolean;
  /** `name` ran a binding that repeats: it may be pressed again for a moment without the prefix. */
  repeat(name: string): void;
}

/** How long a repeatable key may follow itself, as tmux's `repeat-time` is by default. */
const REPEAT_MS = 600;

export function prefixKeys(host: PrefixHost): PrefixKeys {
  // "full": any key is the one that follows the prefix. "repeat": only keys that repeated.
  let state: "off" | "full" | "repeat" = "off";
  let timer: ReturnType<typeof setTimeout> | undefined;
  const repeating = new Set<string>();
  const set = (next: typeof state) => {
    clearTimeout(timer);
    const was = state !== "off";
    state = next;
    if (was !== (next !== "off")) host.onArmed(next !== "off");
  };
  return {
    key(name) {
      if (state === "full") {
        set("off");
        if (name !== "Escape") host.press(name);
        return true;
      }
      if (state === "repeat") {
        set("off");
        if (repeating.has(name)) {
          host.press(name);
          return true;
        }
      }
      if (!host.keys().includes(name)) return false;
      set("full");
      return true;
    },
    arm: () => set(state === "full" ? "off" : "full"),
    armed: () => state !== "off",
    repeat(name) {
      repeating.add(name);
      set("repeat");
      timer = setTimeout(() => set("off"), REPEAT_MS);
    },
  };
}
