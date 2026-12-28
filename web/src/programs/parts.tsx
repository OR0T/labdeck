// What the list of workspaces and a workspace both have.
import { useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { Icon } from "../files/icons";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { openTitles } from "./state";
import type { ProgramFavourite, WindowInfo } from "./types";
import { reason, type Change } from "./usePrograms";

const t = strings.programs;

export const Back = () => (
  <Link className="tb-btn icon" to="/programs" aria-label={t.viewerBack} title={t.viewerBack}>
    <Icon.back />
  </Link>
);

export function Alert({ text }: { text: string }) {
  return text ? (
    <div className="notice bad" role="alert">
      {text}
    </div>
  ) : null;
}

/** Asks before a workspace is closed, and says what is open in it. */
export function CloseDialog({ id, name, windows, change, onClose, onClosed }: { id: string; name: string; windows: WindowInfo[]; change: Change; onClose: () => void; onClosed?: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const titles = openTitles(windows);
  async function close() {
    setBusy(true);
    setError("");
    try {
      await change(() => api.del(`/api/programs/workspaces/${id}`));
    } catch (e) {
      // Closed elsewhere meanwhile.
      if (!(e instanceof ApiError && e.status === 404)) {
        setBusy(false);
        return setError(reason(e));
      }
    }
    onClose();
    onClosed?.();
  }
  return (
    <Dialog title={t.closeTitle} onClose={onClose}>
      <p>{id === "old" ? t.closeOld : t.closeAsk(name)}</p>
      {titles.length > 0 && (
        <div>
          <p>{t.closeWindows}</p>
          <ul className="prog-close-windows">
            {titles.map((title) => (
              <li key={title} className="ellipsis">
                {title}
              </li>
            ))}
          </ul>
        </div>
      )}
      <Alert text={error} />
      <div className="actions">
        <button type="button" className="btn" onClick={onClose}>
          {strings.common.cancel}
        </button>
        <button type="button" className="btn danger" disabled={busy} onClick={close}>
          {t.closeYes}
        </button>
      </div>
    </Dialog>
  );
}

export type Draft = Omit<ProgramFavourite, "id"> & { id: number | null };

/** Makes a favourite, or changes one. */
export function FavouriteDialog({ favourite, change, onClose }: { favourite: Draft; change: Change; onClose: () => void }) {
  const [draft, setDraft] = useState(favourite);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  async function save(event: FormEvent) {
    event.preventDefault();
    setError("");
    setBusy(true);
    const body = { name: draft.name.trim(), line: draft.line.trim() };
    try {
      await change<unknown>(() => (draft.id === null ? api.post("/api/programs/favourites", body) : api.patch(`/api/programs/favourites/${draft.id}`, body)));
      onClose();
    } catch (e) {
      setError(reason(e));
      setBusy(false);
    }
  }
  return (
    <Dialog title={draft.id === null ? t.addFavourite : t.editFavourite} onClose={onClose}>
      <form onSubmit={save}>
        <label className="field">
          <span>{t.name}</span>
          <input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder={t.nameHint} autoFocus maxLength={64} required />
        </label>
        <label className="field">
          <span>{t.line}</span>
          <input className="num" value={draft.line} onChange={(e) => setDraft({ ...draft, line: e.target.value })} placeholder={t.lineHint} autoCapitalize="off" autoCorrect="off" spellCheck={false} required />
        </label>
        <Alert text={error} />
        <div className="actions">
          <button type="button" className="btn" onClick={onClose}>
            {strings.common.cancel}
          </button>
          <button className="btn primary" disabled={busy}>{strings.common.save}</button>
        </div>
      </form>
    </Dialog>
  );
}
