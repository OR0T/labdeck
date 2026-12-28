import { useEffect, useState } from "react";
import { strings } from "../strings";

const t = strings.desktop;
const MOST = 8;

export interface Found {
  label: string;
  alias?: string;
  kind: keyof typeof t.kinds;
  run: () => void;
}

/** A field over the desktop that finds what can be opened by its name. */
export function Search({ items, onClose }: { items: Found[]; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const wanted = query.trim().toLowerCase();
  const found: Found[] = [];
  for (const item of items) {
    if (item.label.toLowerCase().includes(wanted) || item.alias?.toLowerCase().includes(wanted)) found.push(item);
    if (found.length === MOST) break;
  }
  const chosen = Math.min(at, found.length - 1);
  const pick = (item: Found | undefined) => {
    if (!item) return;
    onClose();
    item.run();
  };
  useEffect(() => {
    const key = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose]);
  return (
    <div className="search-veil" onPointerDown={onClose}>
      <div className="search" role="dialog" aria-label={t.search} onPointerDown={(event) => event.stopPropagation()}>
        <input
          autoFocus
          role="combobox"
          aria-expanded={found.length > 0}
          aria-controls="search-found"
          aria-activedescendant={chosen >= 0 ? `search-choice-${chosen}` : undefined}
          aria-label={t.search}
          placeholder={t.searchHint}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setAt(0);
          }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter") pick(found[chosen]);
            else if (event.key === "ArrowDown") setAt(Math.min(chosen + 1, found.length - 1));
            else if (event.key === "ArrowUp") setAt(Math.max(chosen - 1, 0));
            else return;
            event.preventDefault();
          }}
        />
        <ul id="search-found" role="listbox" aria-label={t.search}>
          {found.map((item, index) => (
            <li key={index} id={`search-choice-${index}`} role="option" aria-selected={index === chosen} aria-label={`${item.label} ${t.kinds[item.kind]}`} onPointerEnter={() => setAt(index)} onClick={() => pick(item)}>
              <span className="ellipsis">{item.label}</span>
              <small>{t.kinds[item.kind]}</small>
            </li>
          ))}
        </ul>
        {wanted && found.length === 0 && <p className="search-none">{t.nothing}</p>}
      </div>
    </div>
  );
}
