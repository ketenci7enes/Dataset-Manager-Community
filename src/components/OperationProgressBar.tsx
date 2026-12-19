import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Loader2, XOctagon } from 'lucide-react';
import { useOperationStatus } from '../hooks/useOperationStatus';
import { useDataset } from '../hooks/useDataset';
import { useI18n } from '../i18n';

export default function OperationProgressBar() {
  const { activeOp, cancelOperation } = useOperationStatus();
  const { loading: datasetLoading, progress } = useDataset();
  const { t } = useI18n();
  const [scanCancelling, setScanCancelling] = useState(false);

  useEffect(() => {
    if (!datasetLoading) {
      setScanCancelling(false);
    }
  }, [datasetLoading]);

  if (!activeOp && !datasetLoading) {
    return null;
  }

  let label: string;
  let cancelling: boolean;
  let detail: string | undefined;
  let percent: number | undefined;
  let counterText: string;
  let onCancel: () => void;

  if (activeOp) {
    label = activeOp.label;
    cancelling = Boolean(activeOp.cancelling);
    detail = cancelling ? t('status.cancelling') : activeOp.detail;
    percent =
      activeOp.progress !== undefined && Number.isFinite(activeOp.progress)
        ? Math.min(100, Math.max(0, Math.round(activeOp.progress)))
        : undefined;

    if (percent !== undefined && activeOp.processedFiles !== undefined && activeOp.totalFiles) {
      counterText = `${percent}% · ${activeOp.processedFiles.toLocaleString()} / ${activeOp.totalFiles.toLocaleString()}`;
    } else if (percent !== undefined && activeOp.processedFiles !== undefined) {
      counterText = `${percent}% · ${activeOp.processedFiles.toLocaleString()}`;
    } else if (percent !== undefined) {
      counterText = `${percent}%`;
    } else if (activeOp.processedFiles !== undefined && activeOp.totalFiles && activeOp.processedFiles > 0) {
      counterText = `${activeOp.processedFiles.toLocaleString()} / ${activeOp.totalFiles.toLocaleString()}`;
    } else if (activeOp.totalFiles && activeOp.totalFiles > 0) {
      counterText = `${t('op.inProgress')} · ${activeOp.totalFiles.toLocaleString()}`;
    } else {
      counterText = t('op.inProgress');
    }

    onCancel = cancelOperation;
  } else {
    label = t('status.scanning');
    cancelling = scanCancelling;
    detail = cancelling ? t('status.cancelling') : progress?.stage || undefined;
    const hasScanPct = Boolean(progress && progress.total > 0);
    percent =
      hasScanPct && progress
        ? Math.min(100, Math.max(0, Math.round((progress.current / progress.total) * 100)))
        : undefined;
    counterText =
      hasScanPct && progress
        ? `${percent}% · ${progress.current.toLocaleString()} / ${progress.total.toLocaleString()}`
        : t('op.inProgress');
    onCancel = () => {
      if (scanCancelling) return;
      setScanCancelling(true);
      invoke('cancel_scan').catch(() => {});
    };
  }

  return (
    <div className="job-strip">
      <div className="flex items-center gap-2 min-w-0">
        <Loader2 size={15} className="animate-spin text-[var(--accent)] shrink-0" />
        <span className="text-[13px] font-semibold text-[var(--text)] truncate">{label}</span>
        {detail && <span className="text-[12px] text-[var(--text-secondary)] truncate">{detail}</span>}
      </div>
      <span className="text-[12px] font-mono tabular-nums text-[var(--text-secondary)] shrink-0">
        {counterText}
      </span>
      <div
        className="progress-bar-track flex-1"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-label={label}
      >
        {percent !== undefined ? (
          <div className="progress-bar-fill" style={{ width: `${percent}%` }} />
        ) : (
          <div className="progress-bar-indeterminate" />
        )}
      </div>
      {(!activeOp || activeOp.cancellable) && (
        <button
          type="button"
          onClick={onCancel}
          disabled={cancelling}
          aria-label={t('status.cancelOperation')}
          className="btn-danger h-[22px] text-[11px] px-2"
        >
          <XOctagon size={14} strokeWidth={2} />
          <span>{cancelling ? t('status.cancelling') : t('status.cancel')}</span>
        </button>
      )}
    </div>
  );
}
