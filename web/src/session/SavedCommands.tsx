import { useCallback, useEffect, useState, type FormEvent } from "react";
import { api, ApiError, type SavedCommand } from "../api";
import { strings } from "../strings";
import { ActionSheet, Dialog } from "../ui/Dialog";
import { useLongPress } from "../ui/useLongPress";

const t = strings.terminal;

interface Props {
  /** True while the "save a command" dialog should be open. */
  saving: boolean;
  /** What is in the input line, offered as the command to save. */
  draft: string;
  onSavingDone: () => void;
  onRun: (text: string) => void;
}

/** Commands saved on the server: tap to run, hold to remove. */
export function SavedCommands({ saving, draft, onSavingDone, onRun }: Props) {
  const [commands, setCommands] = useState<SavedCommand[]>([]);
  const [removing, setRemoving] = useState<SavedCommand | null>(null);

  const load = useCallback(() => {
    api.get<SavedCommand[]>("/api/commands").then(setCommands, () => {});
  }, []);
  useEffect(load, [load]);

  return (
    <>
      {commands.length > 0 && (
        <div className="chips">
          {commands.map((command) => (
            <Chip key={command.id} command={command} onRun={onRun} onHold={() => setRemoving(command)} />
          ))}
        </div>
      )}
      {saving && (
        <SaveDialog
          draft={draft}
          onClose={onSavingDone}
          onSaved={() => {
            onSavingDone();
            load();
          }}
        />
      )}
      {removing && (
        <ActionSheet label={removing.text} onClose={() => setRemoving(null)}>
          <div className="sheet-title num ellipsis">{removing.text}</div>
          <button
            className="danger"
            onClick={async () => {
              await api.del(`/api/commands/${removing.id}`).catch(() => {});
              setRemoving(null);
              load();
            }}
          >
            {t.remove}
          </button>
        </ActionSheet>
      )}
    </>
  );
}

function Chip({ command, onRun, onHold }: { command: SavedCommand; onRun: (text: string) => void; onHold: () => void }) {
  const press = useLongPress(onHold);
  return (
    <button className="chip num" onClick={() => onRun(command.text)} {...press} onPointerDown={(e) => { e.preventDefault(); press.onPointerDown(e); }}>
      {command.text}
    </button>
  );
}

function SaveDialog({ draft, onClose, onSaved }: { draft: string; onClose: () => void; onSaved: () => void }) {
  const [text, setText] = useState(draft);
  const [error, setError] = useState("");
  async function submit(event: FormEvent) {
    event.preventDefault();
    try {
      await api.post("/api/commands", { text });
      onSaved();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }
  return (
    <Dialog title={t.save} onClose={onClose}>
      <form onSubmit={submit}>
        <label className="field">
          <span>{t.command}</span>
          <input className="num" value={text} onChange={(e) => setText(e.target.value)} autoFocus autoCapitalize="off" autoCorrect="off" spellCheck={false} required />
        </label>
        <p>{t.saveHelp}</p>
        {error && (
          <div className="notice bad" role="alert">
            {error}
          </div>
        )}
        <div className="actions">
          <button type="button" className="btn" onClick={onClose}>
            {strings.common.cancel}
          </button>
          <button className="btn primary">{strings.common.save}</button>
        </div>
      </form>
    </Dialog>
  );
}
