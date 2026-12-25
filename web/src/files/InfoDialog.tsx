import { useEffect, useState } from "react";
import { ApiError } from "../api";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { chmodItem, getFileInfo } from "./api";
import { fileKindLabel, fileSize, formatMode, formatModified, formatOctal } from "./format";
import { FileTypeIcon } from "./icons";
import { safeDisplayName, type FileInfo } from "./types";

const t = strings.files;

export interface InfoDialogProps {
  path: string;
  onClose: () => void;
  onChanged: () => void;
}

const PERM_ROWS: { label: string; bits: [number, number, number] }[] = [
  { label: t.permOwner, bits: [0o400, 0o200, 0o100] },
  { label: t.permGroup, bits: [0o040, 0o020, 0o010] },
  { label: t.permOther, bits: [0o004, 0o002, 0o001] },
];

export function InfoDialog({ path, onClose, onChanged }: InfoDialogProps) {
  const [info, setInfo] = useState<FileInfo | null>(null);
  const [mode, setMode] = useState(0);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let alive = true;
    getFileInfo(path).then(
      (data) => {
        if (!alive) return;
        setInfo(data);
        setMode(data.mode & 0o7777);
      },
      (e) => {
        if (!alive) return;
        setError(e instanceof ApiError ? e.message : String(e));
      },
    );
    return () => {
      alive = false;
    };
  }, [path]);

  function toggleBit(bit: number) {
    setMode((m) => m ^ bit);
  }

  async function applyChmod() {
    if (!info || info.symlink) return;
    setSaving(true);
    setError("");
    try {
      await chmodItem(path, mode);
      setInfo({ ...info, mode });
      onChanged();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog title={t.infoTitle} onClose={onClose}>
      <div className="info-dialog">
        {error && (
          <div className="files-banner bad" role="alert">
            {error}
          </div>
        )}
        {!info ? (
          <p className="empty-note">{strings.loading}</p>
        ) : (
          <>
            <div className="info-head">
              <FileTypeIcon
                entry={{ name: info.name, kind: info.kind, symlink: info.symlink, broken: info.broken }}
                size={32}
              />
              <div className="info-head-text">
                <div className="info-name">{safeDisplayName(info.name)}</div>
                <div className="info-kind">
                  {fileKindLabel({ name: info.name, kind: info.kind, symlink: info.symlink, broken: info.broken })}
                </div>
              </div>
            </div>

            <dl className="info-grid">
              <dt>{t.infoPath}</dt>
              <dd className="num break">{info.path}</dd>
              {info.symlink && info.symlink_target && (
                <>
                  <dt>{t.infoTarget}</dt>
                  <dd className="num break">{info.symlink_target}</dd>
                </>
              )}
              <dt>{t.infoSize}</dt>
              <dd className="num">
                {info.dir_size !== null && info.item_count !== null
                  ? t.infoDirSize(fileSize(info.dir_size), info.item_count, Boolean(info.dir_truncated))
                  : `${fileSize(info.size)} (${info.size.toLocaleString()} B)`}
              </dd>
              <dt>{t.infoOwner}</dt>
              <dd className="num">
                {info.owner} ({info.uid})
              </dd>
              <dt>{t.infoGroup}</dt>
              <dd className="num">
                {info.group} ({info.gid})
              </dd>
              <dt>{t.infoModified}</dt>
              <dd className="num">{formatModified(info.modified)}</dd>
              <dt>{t.infoAccessed}</dt>
              <dd className="num">{formatModified(info.accessed)}</dd>
            </dl>

            <div className="info-perms">
              <div className="info-perms-head">
                <span>{t.infoPermissions}</span>
                <span className="num info-mode-val">
                  {formatMode(mode)} ({formatOctal(mode)})
                </span>
              </div>
              {info.symlink ? (
                <p className="info-note">{t.permSymlinkNote}</p>
              ) : (
                <>
                  <table className="perm-table">
                    <thead>
                      <tr>
                        <th />
                        <th>{t.permRead}</th>
                        <th>{t.permWrite}</th>
                        <th>{t.permExec}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {PERM_ROWS.map((row) => (
                        <tr key={row.label}>
                          <th>{row.label}</th>
                          {row.bits.map((bit, idx) => (
                            <td key={bit}>
                              <input
                                type="checkbox"
                                aria-label={`${row.label} ${[t.permRead, t.permWrite, t.permExec][idx]}`}
                                checked={(mode & bit) !== 0}
                                onChange={() => toggleBit(bit)}
                              />
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  <div className="actions">
                    <button type="button" className="btn" onClick={onClose}>
                      {strings.common.cancel}
                    </button>
                    <button
                      type="button"
                      className="btn primary"
                      disabled={saving || mode === (info.mode & 0o7777)}
                      onClick={() => void applyChmod()}
                    >
                      {t.permApply}
                    </button>
                  </div>
                </>
              )}
            </div>
            {info.symlink && (
              <div className="actions">
                <button type="button" className="btn primary" onClick={onClose}>
                  {t.done}
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
