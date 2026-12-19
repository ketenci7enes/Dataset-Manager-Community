import { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Loader2, Undo2, X } from 'lucide-react';
import ErrorBanner from './ErrorBanner';
import Dialog from './Dialog';
import { useOperationStatus, UndoTrashItem } from '../hooks/useOperationStatus';
import { useDataset } from '../hooks/useDataset';
import { useI18n } from '../i18n';
import { UnifiedDataset } from '../types/dataset';

export default function UndoToast() {
  const { undoTrash, trashHistory, markRestored, activeOp, clearUndoTrash, pushLog, announce } =
    useOperationStatus();
  const { setDataset, loading, dataset } = useDataset();
  const { t } = useI18n();
  const [restoring, setRestoring] = useState(false);

  const [open, setOpen] = useState(false);
  const [error, setError] = useState<unknown>(null);
  useEffect(() => {
    const show = () => {
      setOpen(true);
      setError(null);
    };
    window.addEventListener('dm:trash', show);
    return () => window.removeEventListener('dm:trash', show);
  }, []);
  const busy = restoring || loading || Boolean(activeOp) || !dataset;

  const handleUndo = async (item: UndoTrashItem) => {
    if (busy) return;
    setError(null);
    setRestoring(true);
    try {
      const restored = await invoke<UnifiedDataset>('restore_deleted_images', {
        batchId: item.batchId,
      });
      const msg = t('trash.restored', { count: item.count });
      setDataset(restored);
      markRestored(item.batchId);
      pushLog(msg, 'success');
      announce(msg, 'polite');
    } catch (err) {
      setError(err);
      const errText = err instanceof Error ? err.message : String(err);
      const errMsg = t('trash.restoreFailed', { error: errText });
      pushLog(errMsg, 'error');
      announce(errMsg, 'assertive');
    } finally {
      setRestoring(false);
    }
  };

  if (open)
    return (
      <Dialog ariaLabel={t('wb.trash')} onClose={() => setOpen(false)} panelClassName="w-full max-w-xl">
        <div className="panel-head">
          <h2 className="font-semibold">{t('wb.trash')} · .dm-trash</h2>
          <button className="icon-btn" aria-label={t('common.close')} onClick={() => setOpen(false)}>
            <X size={14} />
          </button>
        </div>
        <p className="p-3 text-muted">{t(trashHistory.length ? 'wb.history' : 'wb.emptyTrash')}</p>
        {error != null && <ErrorBanner error={error} />}
        {trashHistory.map((item) => (
          <div className="flex items-center gap-3 px-3 py-2 border-t border-border" key={item.batchId}>
            <time className="font-mono selectable" title={item.batchId}>
              {new Date(item.created).toLocaleString()}
            </time>
            <span className="font-mono ml-auto">
              {item.count} {t('status.imagesShort')}
            </span>
            <button className="btn-secondary" disabled={busy} onClick={() => handleUndo(item)}>
              {t('wb.restore')}
            </button>
          </div>
        ))}
      </Dialog>
    );
  if (!undoTrash) return null;
  return (
    <div
      role="status"
      className="fixed bottom-9 right-4 z-50 bg-[var(--bg-elevated)] border rounded-[4px] border-[var(--border-strong)] shadow-md px-3.5 py-2.5 flex items-center gap-3"
    >
      <span className="text-[12.5px] text-[var(--text)]">
        {t('trash.movedToTrash', { count: undoTrash.count })}
      </span>
      <button
        type="button"
        onClick={() => handleUndo(undoTrash)}
        disabled={busy}
        className="btn-primary h-[28px] px-2.5 text-[12px]"
      >
        {restoring ? (
          <Loader2 size={13} strokeWidth={1.75} className="animate-spin" />
        ) : (
          <Undo2 size={13} strokeWidth={1.75} />
        )}
        <span>{restoring ? t('trash.restoring') : t('trash.undo')}</span>
      </button>
      <button
        type="button"
        onClick={clearUndoTrash}
        disabled={restoring}
        className="icon-btn"
        aria-label={t('common.close')}
      >
        <X size={14} strokeWidth={1.75} />
      </button>
    </div>
  );
}
