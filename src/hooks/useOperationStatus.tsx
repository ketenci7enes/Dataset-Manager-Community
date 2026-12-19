import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useI18n } from '../i18n';
import { useWorkspace } from './useWorkspace';

export interface OperationLogEntry {
  id: string;
  time: string;
  level: 'info' | 'success' | 'warn' | 'error';
  text: string;
}

export interface ActiveOperation {
  label: string;
  progress?: number;
  processedFiles?: number;
  totalFiles?: number;
  detail?: string;
  cancellable: boolean;
  cancelling?: boolean;
}

export interface LiveAnnouncement {
  id: number;
  text: string;
  politeness: 'polite' | 'assertive';
}

export interface UndoTrashItem {
  workspacePath: string | undefined;
  batchId: string;
  count: number;
  created: number;
}

interface StartOperationOptions {
  totalFiles?: number;
  onCancel?: () => void;
}

interface OperationStatusContextValue {
  activeOp: ActiveOperation | null;
  logs: OperationLogEntry[];
  drawerOpen: boolean;
  setDrawerOpen: (v: boolean | ((prev: boolean) => boolean)) => void;
  startOperation: (label: string, opts?: StartOperationOptions) => void;
  updateOperation: (patch: Partial<Omit<ActiveOperation, 'cancellable'>>) => void;
  finishOperation: (summary?: string, level?: 'success' | 'error') => void;
  cancelOperation: () => void;
  pushLog: (text: string, level?: 'info' | 'success' | 'warn' | 'error') => void;
  clearLogs: () => void;
  announcement: LiveAnnouncement | null;
  announce: (text: string, politeness?: 'polite' | 'assertive') => void;
  trashHistory: UndoTrashItem[];
  markRestored: (batchId: string) => void;
  undoTrash: UndoTrashItem | null;
  showUndoTrash: (batchId: string, count: number) => void;
  clearUndoTrash: () => void;
}

const OperationStatusContext = createContext<OperationStatusContextValue | undefined>(undefined);

function clampPercent(value: number): number {
  return Math.max(0, Math.min(100, value));
}

function asFiniteNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

function formatLogTime(): string {
  return new Date().toLocaleTimeString([], {
    hour12: false,
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

export function OperationStatusProvider({ children }: { children: ReactNode }) {
  const [activeOp, setActiveOpState] = useState<ActiveOperation | null>(null);
  const [logs, setLogs] = useState<OperationLogEntry[]>([]);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [announcement, setAnnouncement] = useState<LiveAnnouncement | null>(null);
  const [trashHistory, setTrashHistory] = useState<UndoTrashItem[]>(() => {
    try {
      const items = JSON.parse(localStorage.getItem('dataset-manager-trash-history') || '[]');
      return Array.isArray(items) ? items.filter(item => item && typeof item.batchId === 'string' &&
        typeof item.workspacePath === 'string' && Number.isFinite(item.created) && Number.isFinite(item.count)) : [];
    } catch { return []; }
  });
  useEffect(() => {
    try { localStorage.setItem('dataset-manager-trash-history', JSON.stringify(trashHistory)); } catch {}
  }, [trashHistory]);
  const [undoTrash, setUndoTrash] = useState<UndoTrashItem | null>(null);
  const onCancelRef = useRef<(() => void) | null>(null);
  const activeOpRef = useRef<ActiveOperation | null>(null);
  const undoTimerRef = useRef<number | null>(null);
  const cancelTimerRef = useRef<number | null>(null);
  const seqRef = useRef(0);
  const { t } = useI18n();
  const workspacePath = useWorkspace().currentWorkspace?.path;

  const clearCancelTimer = useCallback(() => {
    if (cancelTimerRef.current !== null) {
      window.clearTimeout(cancelTimerRef.current);
      cancelTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    return () => {
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
      clearCancelTimer();
    };
  }, [clearCancelTimer]);

  const setActiveOp = useCallback((next: ActiveOperation | null | ((prev: ActiveOperation | null) => ActiveOperation | null)) => {
    setActiveOpState((prev) => {
      const resolved = typeof next === 'function' ? next(prev) : next;
      activeOpRef.current = resolved;
      return resolved;
    });
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const applyProgress = (update: {
      progress?: number;
      processedFiles?: number;
      totalFiles?: number;
      detail?: string;
    }) => {
      setActiveOp((prev) => {
        if (!prev) {
          return prev;
        }
        return {
          ...prev,
          progress: update.progress ?? prev.progress,
          processedFiles: update.processedFiles ?? prev.processedFiles,
          totalFiles: update.totalFiles ?? prev.totalFiles,
          detail: update.detail ?? prev.detail,
          cancelling: prev.cancelling,
        };
      });
    };

    const subscribe = async <T,>(event: string, handler: (payload: T) => void) => {
      try {
        const unlisten = await listen<T>(event, ({ payload }) => {
          if (!disposed) {
            handler(payload);
          }
        });
        if (disposed) {
          unlisten();
        } else {
          unlisteners.push(unlisten);
        }
      } catch {
      }
    };

    subscribe<{ kind?: string; processed?: number; total?: number; percent?: number; message?: string }>(
      'job-progress',
      (payload) => {
        const processed = asFiniteNumber(payload.processed);
        const total = asFiniteNumber(payload.total);
        const rawPercent = asFiniteNumber(payload.percent);
        const progress =
          rawPercent !== undefined
            ? clampPercent(rawPercent)
            : total !== undefined && total > 0 && processed !== undefined
              ? clampPercent((processed / total) * 100)
              : undefined;
        applyProgress({
          progress,
          processedFiles: processed,
          totalFiles: total,
          detail: payload.message,
        });
      },
    );

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [setActiveOp]);

  const pushLog = useCallback((text: string, level: 'info' | 'success' | 'warn' | 'error' = 'info') => {
    const id = `${Date.now()}-${++seqRef.current}`;
    const entry: OperationLogEntry = {
      id,
      time: formatLogTime(),
      level,
      text,
    };
    setLogs((prev) => [...prev.slice(-199), entry]);
  }, []);

  const clearLogs = useCallback(() => {
    setLogs([]);
  }, []);

  const announce = useCallback((text: string, politeness: 'polite' | 'assertive' = 'polite') => {
    setAnnouncement({
      id: ++seqRef.current,
      text,
      politeness,
    });
  }, []);

  const clearUndoTrash = useCallback(() => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    setUndoTrash(null);
  }, []);

  const markRestored = useCallback((batchId: string) => {
    setTrashHistory(rows => rows.filter(row => row.batchId !== batchId));
    setUndoTrash(item => item?.batchId === batchId ? null : item);
  }, []);

  const showUndoTrash = useCallback((batchId: string, count: number) => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
    }
    const item = { batchId, count, workspacePath, created: Date.now() };
    setTrashHistory(rows => [item, ...rows]);
    setUndoTrash(item);
    undoTimerRef.current = window.setTimeout(() => {
      undoTimerRef.current = null;
      setUndoTrash(null);
    }, 10000);
  }, [workspacePath]);

  const startOperation = useCallback((label: string, opts?: StartOperationOptions) => {
    clearCancelTimer();
    onCancelRef.current = opts?.onCancel ?? null;
    setActiveOp({
      label,
      totalFiles: opts?.totalFiles,
      processedFiles: opts?.totalFiles !== undefined ? 0 : undefined,
      cancellable: Boolean(opts?.onCancel),
      cancelling: false,
    });
    pushLog(label, 'info');
  }, [clearCancelTimer, pushLog, setActiveOp]);

  const updateOperation = useCallback((patch: Partial<Omit<ActiveOperation, 'cancellable'>>) => {
    setActiveOp((prev) => (prev ? { ...prev, ...patch } : prev));
  }, [setActiveOp]);

  const finishOperation = useCallback((summary?: string, level: 'success' | 'error' = 'success') => {
    clearCancelTimer();
    onCancelRef.current = null;
    setActiveOp(null);
    if (summary) {
      pushLog(summary, level);
      announce(summary, level === 'error' ? 'assertive' : 'polite');
    }
  }, [announce, clearCancelTimer, pushLog, setActiveOp]);

  const cancelOperation = useCallback(() => {
    const current = activeOpRef.current;
    if (current?.cancelling) {
      return;
    }
    const cancelFn = onCancelRef.current;
    onCancelRef.current = null;
    if (cancelFn) {
      cancelFn();
    } else {
      invoke('cancel_active_job').catch(() => {});
    }
    const message = current
      ? t('op.cancelledLabel', { label: current.label })
      : t('op.cancelled');
    pushLog(message, 'warn');
    announce(message, 'polite');
    clearCancelTimer();
    if (current) {
      setActiveOp((prev) => (prev ? { ...prev, cancelling: true } : prev));
      cancelTimerRef.current = window.setTimeout(() => {
        cancelTimerRef.current = null;
        onCancelRef.current = null;
        setActiveOp(null);
      }, 6000);
    } else {
      setActiveOp(null);
    }
  }, [announce, clearCancelTimer, pushLog, setActiveOp, t]);

  const value = useMemo<OperationStatusContextValue>(() => ({
    activeOp,
    logs,
    drawerOpen,
    setDrawerOpen,
    startOperation,
    updateOperation,
    finishOperation,
    cancelOperation,
    pushLog,
    clearLogs,
    announcement,
    announce,
    trashHistory: trashHistory.filter(item => item.workspacePath === workspacePath),
    markRestored,
    undoTrash: undoTrash?.workspacePath === workspacePath ? undoTrash : null,
    showUndoTrash,
    clearUndoTrash,
  }), [
    activeOp,
    logs,
    drawerOpen,
    startOperation,
    updateOperation,
    finishOperation,
    cancelOperation,
    pushLog,
    clearLogs,
    announcement,
    announce,
    undoTrash, trashHistory, markRestored,
    workspacePath,
    showUndoTrash,
    clearUndoTrash,
  ]);

  return (
    <OperationStatusContext.Provider value={value}>
      {children}
    </OperationStatusContext.Provider>
  );
}

export function useOperationStatus(): OperationStatusContextValue {
  const ctx = useContext(OperationStatusContext);
  if (!ctx) {
    throw new Error('useOperationStatus must be used within an OperationStatusProvider');
  }
  return ctx;
}
