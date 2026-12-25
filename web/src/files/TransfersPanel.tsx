import { strings } from "../strings";
import { fileSize, formatSpeed } from "./format";
import { Icon } from "./icons";
import type { TransferItem } from "./types";

const t = strings.files;

export interface TransfersPanelProps {
  items: TransferItem[];
  onCancel: (id: string) => void;
  onRetry: (id: string) => void;
  onClearFinished: () => void;
  onClose: () => void;
}

export function TransfersPanel({ items, onCancel, onRetry, onClearFinished, onClose }: TransfersPanelProps) {
  const hasFinished = items.some((i) => i.status === "done" || i.status === "cancelled" || i.status === "skipped");

  return (
    <section className="transfers-panel" aria-label={t.transfers}>
      <header className="transfers-head">
        <h2>{t.transfers}</h2>
        <div className="transfers-head-actions">
          {hasFinished && (
            <button type="button" className="tb-btn" onClick={onClearFinished}>
              {t.transferClear}
            </button>
          )}
          <button type="button" className="tb-btn icon" aria-label={strings.common.cancel} onClick={onClose}>
            <Icon.close />
          </button>
        </div>
      </header>
      <div className="transfers-list">
        {items.map((item) => {
          const pct = item.size > 0 ? Math.min(100, Math.round((item.loaded / item.size) * 100)) : item.status === "done" ? 100 : 0;
          const speed = item.status === "uploading" ? formatSpeed(item.speedBps) : "";
          const badge =
            item.status === "done" ? t.transferDone :
            item.status === "cancelled" ? t.transferCancelled :
            item.status === "skipped" ? t.transferSkipped :
            item.status === "error" ? (item.error || t.transferFailed) :
            item.status === "uploading" ? `${pct}%${speed ? ` · ${speed}` : ""}` :
            "…";

          return (
            <div key={item.id} className={`transfer-row status-${item.status}`}>
              <div className="transfer-main">
                <div className="transfer-top">
                  <span className="transfer-name ellipsis" title={item.destPath}>
                    {item.displayName}
                  </span>
                  <span className="transfer-meta num">{badge}</span>
                </div>
                <div className="transfer-bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
                  <div className="transfer-bar-fill" style={{ width: `${pct}%` }} />
                </div>
                <div className="transfer-sub num">
                  {item.status === "uploading"
                    ? `${fileSize(item.loaded)} / ${fileSize(item.size)}`
                    : fileSize(item.size)}
                </div>
              </div>
              <div className="transfer-actions">
                {(item.status === "uploading" || item.status === "queued") && (
                  <button type="button" className="tb-btn" onClick={() => onCancel(item.id)}>
                    {t.transferCancel}
                  </button>
                )}
                {(item.status === "error" || item.status === "cancelled") && (
                  <button type="button" className="tb-btn" onClick={() => onRetry(item.id)}>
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
