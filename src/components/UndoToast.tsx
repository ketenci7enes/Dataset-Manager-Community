import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Loader2, Undo2, X } from 'lucide-react';
import { useOperationStatus } from '../hooks/useOperationStatus';
import { useDataset } from '../hooks/useDataset';
import { useI18n } from '../i18n';
import { UnifiedDataset } from '../types/dataset';

export default function UndoToast() {
  const { undoTrash, clearUndoTrash, pushLog, announce } = useOperationStatus();
  const { setDataset } = useDataset();
  const { t } = useI18n();
  const [restoring, setRestoring] = useState(false);

  if (!undoTrash) {
    return null;
  }

  const handleUndo = async () => {
    if (restoring) return;
    setRestoring(true);
    try {
      const restored = await invoke<UnifiedDataset>('restore_deleted_images', {
        batchId: undoTrash.batchId,
      });
      const msg = t('trash.restored', { count: undoTrash.count });
      setDataset(restored);
      clearUndoTrash();
      pushLog(msg, 'success');
      announce(msg, 'polite');
    } catch (err) {
      const errText = err instanceof Error ? err.message : String(err);
      const errMsg = t('trash.restoreFailed', { error: errText });
      pushLog(errMsg, 'error');
      announce(errMsg, 'assertive');
    } finally {
      setRestoring(false);
    }
  };

  return (
    <div
      role="status"
      className="fixed bottom-9 right-4 z-50 panel border-[var(--border-strong)] shadow-md px-3.5 py-2.5 flex items-center gap-3"
    >
      <span className="text-[12.5px] text-[var(--text)]">
        {t('trash.movedToTrash', { count: undoTrash.count })}
      </span>
      <button
        type="button"
        onClick={handleUndo}
        disabled={restoring}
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
