import { strings } from "../strings";
import { fileSize } from "./format";

const t = strings.files;

export interface StatusBarProps {
  totalCount: number;
  selectedCount: number;
  selectedBytes: number;
  freeBytes: number | null;
  truncated: boolean;
  statusNote: string;
  activeTransfers: number;
  totalTransfers: number;
  transfersOpen: boolean;
  onToggleTransfers: () => void;
}

export function StatusBar({
  totalCount,
  selectedCount,
  selectedBytes,
  freeBytes,
  truncated,
  statusNote,
  activeTransfers,
  totalTransfers,
  transfersOpen,
  onToggleTransfers,
}: StatusBarProps) {
  return (
    <footer className="files-status" role="status" aria-live="polite">
      <div className="files-status-left">
        <span className="num">{t.itemCount(totalCount)}</span>
        {selectedCount > 0 && (
          <>
            <span className="status-dot" aria-hidden="true">·</span>
            <span className="num status-selected">
              {t.selectedSummary(selectedCount, selectedBytes > 0 ? fileSize(selectedBytes) : "")}
            </span>
          </>
        )}
        {truncated && (
          <>
            <span className="status-dot" aria-hidden="true">·</span>
            <span className="status-warn">{t.truncated}</span>
          </>
        )}
        {statusNote && (
          <>
            <span className="status-dot" aria-hidden="true">·</span>
            <span className="status-note ellipsis">{statusNote}</span>
          </>
        )}
      </div>
      <div className="files-status-right">
        {totalTransfers > 0 && (
          <button
            type="button"
            className={`status-transfers-btn${activeTransfers > 0 ? " active" : ""}`}
            aria-expanded={transfersOpen}
            onClick={onToggleTransfers}
          >
            {t.transfersCount(activeTransfers, totalTransfers)}
          </button>
        )}
        {freeBytes !== null && <span className="num">{t.freeSpace(fileSize(freeBytes))}</span>}
      </div>
    </footer>
  );
}
