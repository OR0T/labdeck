import { memo, useId } from "react";
import { strings } from "../strings";
import { fileSize, formatSpeed } from "./format";
import { Icon } from "./icons";
import { safeDisplayName, type TransferItem } from "./types";

const t = strings.files;

export interface TransfersPanelProps {
  items: TransferItem[];
  onCancel: (id: string) => void;
  onRetry: (id: string) => void;
  onClearFinished: () => void;
  onClose: () => void;
}

export function TransfersPanel({ items, onCancel, onRetry, onClearFinished, onClose }: TransfersPanelProps) {
  const panelId = useId();
  const done = items.reduce((n, item) => n + Number(item.status === "done"), 0);
  const hasFinished = done > 0 || items.some((i) => i.status === "cancelled" || i.status === "skipped");

  return (
    <section className="transfers-panel" aria-label={t.transfers}>
      <header className="transfers-head">
        <h2>{t.transfers} <span className="num">{t.transferDone} {done}/{items.length}</span></h2>
        <div className="transfers-head-actions">
          {hasFinished && (
            <button type="button" className="tb-btn" onClick={onClearFinished}>
              {t.transferClear}
            </button>
          )}
          <button type="button" className="tb-btn icon" aria-label={`${t.transfers} ${strings.notices.close}`} onClick={onClose}>
            <Icon.close />
          </button>
        </div>
      </header>
      <div className="transfers-list">
        {items.map((item) => {
          const name = safeDisplayName(item.displayName);
          const nameId = `${panelId}-name-${item.id}`;
          return (
            <div key={item.id} className={`transfer-row status-${item.status}`}>
              <TransferDetails item={item} name={name} nameId={nameId} />
              <div className="transfer-actions">
                {(item.status === "uploading" || item.status === "queued") && (
                  <button type="button" className="tb-btn" aria-describedby={nameId} onClick={() => onCancel(item.id)}>
                    {t.transferCancel}
                  </button>
                )}
                {(item.status === "error" || item.status === "cancelled") && (
                  <button type="button" className="tb-btn" aria-describedby={nameId} onClick={() => onRetry(item.id)}>
                    {t.transferRetry}
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

/** Only one file changes on a progress event. Skip the other rows' formatting and layout. */
const TransferDetails = memo(function TransferDetails({ item, name, nameId }: { item: TransferItem; name: string; nameId: string }) {
  const uploading = item.status === "uploading";
  const pct = item.size > 0 ? Math.min(100, Math.floor((item.loaded / item.size) * 100)) : 0;
  const speed = uploading ? formatSpeed(item.speedBps) : "";
  const badge =
    item.status === "done" ? t.transferDone :
    item.status === "cancelled" ? t.transferCancelled :
    item.status === "skipped" ? t.transferSkipped :
    item.status === "error" ? t.transferFailed :
    uploading ? (pct === 100 ? t.saving : `${pct}%${speed ? ` · ${speed}` : ""}`) :
    "…";
  return (
    <div className="transfer-main">
      <div className="transfer-top">
        <span id={nameId} className="transfer-name ellipsis" title={safeDisplayName(item.destPath)}>{name}</span>
        <span className="transfer-meta num">{badge}</span>
      </div>
      {uploading && (
        <div className="transfer-bar" role="progressbar" aria-label={name} aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
          <div className="transfer-bar-fill" style={{ width: `${pct}%` }} />
        </div>
      )}
      {item.status === "error" && item.error ? (
        <div className="transfer-error">{item.error}</div>
      ) : (
        <div className="transfer-sub num">{uploading ? `${fileSize(item.loaded)} / ${fileSize(item.size)}` : fileSize(item.size)}</div>
      )}
    </div>
  );
});
