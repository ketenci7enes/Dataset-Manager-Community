import { useEffect, useRef, useState } from 'react';
import { Check, ChevronDown, Terminal } from 'lucide-react';
import { useWorkspace } from '../hooks/useWorkspace';
import { useDataset } from '../hooks/useDataset';
import { useOperationStatus } from '../hooks/useOperationStatus';
import { TFunc, useI18n } from '../i18n';
import { DetectedFormat } from '../types/dataset';

function pathBasename(p?: string): string {
  if (!p) return '';
  const cleaned = p.replace(/[\\/]+$/, '');
  return cleaned.split(/[\\/]/).pop() || '';
}

function getFormatDetail(fmt: DetectedFormat, t: TFunc): string {
  switch (fmt.type) {
    case 'YOLO':
      return pathBasename(fmt.classes_file) || 'data.yaml / classes.txt';
    case 'COCO':
      return pathBasename(fmt.annotation_file);
    case 'VOC':
      return pathBasename(fmt.annotations_dir) || 'Annotations';
    case 'LabelStudio':
      return pathBasename(fmt.json_file);
    case 'TFRecord':
      return `${fmt.record_files.length} tfrecord`;
    case 'HuggingFace':
      return `${fmt.files.length} parquet/arrow`;
    case 'RawImages':
      return `${t('status.rawImages')} (${fmt.image_count})`;
    case 'Mixed':
      return `${fmt.formats.length} formats`;
    case 'Unknown':
      return '';
  }
}

export default function StatusBar() {
  const { currentWorkspace } = useWorkspace();
  const { dataset, loading, stats } = useDataset();
  const { activeOp, logs, drawerOpen, setDrawerOpen, clearLogs } = useOperationStatus();
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const handleCopyPath = () => {
    if (!currentWorkspace) return;
    navigator.clipboard?.writeText(currentWorkspace.path).catch(() => {});
    setCopied(true);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      setCopied(false);
      copyTimerRef.current = null;
    }, 1500);
  };

  const detail = currentWorkspace ? getFormatDetail(currentWorkspace.detected_format, t) : '';

  return (
    <>
      {drawerOpen && (
        <div className="h-[140px] shrink-0 border-t border-[var(--border)] bg-[var(--surface)] flex flex-col">
          <div className="h-[24px] px-3 border-b border-[var(--border)] flex items-center justify-between text-[11.5px] font-medium text-[var(--text-secondary)]">
            <div className="flex items-center gap-1.5">
              <Terminal size={12} strokeWidth={1.75} />
              <span>
                {t('status.logs')} ({logs.length})
              </span>
            </div>
            <div className="flex items-center gap-2.5">
              <button type="button" onClick={clearLogs} className="hover:text-[var(--text)] transition-colors">
                {t('status.clearLogs')}
              </button>
              <button
                type="button"
                onClick={() => setDrawerOpen(false)}
                aria-label={t('common.close')}
                className="hover:text-[var(--text)] transition-colors inline-flex items-center"
              >
                <ChevronDown size={13} strokeWidth={1.75} />
              </button>
            </div>
          </div>
          <div className="flex-1 overflow-y-auto px-3 py-1.5 font-mono text-[11.5px] space-y-0.5 selectable">
            {logs.map((entry) => {
              const colorClass =
                entry.level === 'success'
                  ? 'text-[var(--success)]'
                  : entry.level === 'error'
                    ? 'text-[var(--danger)]'
                    : entry.level === 'warn'
                      ? 'text-[var(--warning)]'
                      : 'text-[var(--text-secondary)]';
              return (
                <div key={entry.id} className="flex items-start gap-2">
                  <span className="text-[var(--text-muted)] shrink-0">[{entry.time}]</span>
                  <span className={colorClass}>{entry.text}</span>
                </div>
              );
            })}
          </div>
        </div>
      )}

      <footer className="status-strip h-[26px] shrink-0 border-t border-[var(--border)] bg-[var(--surface)] px-3 flex items-center justify-between gap-4 text-[11.5px] text-[var(--text-secondary)]">
        <div className="flex items-center gap-2 min-w-0">
          {currentWorkspace ? (
            <>
              <button
                type="button"
                onClick={handleCopyPath}
                title={copied ? t('status.copiedPath') : t('status.copyPathHint')}
                className="flex items-center gap-1.5 min-w-0 hover:text-[var(--text)] transition-colors"
              >
                <span className="truncate max-w-[380px] file-path">{currentWorkspace.path}</span>
                {copied && <Check size={11} className="text-[var(--success)] shrink-0" />}
              </button>
              <span className="text-[var(--text-muted)]">·</span>
              <span className="text-[var(--text)]">{currentWorkspace.detected_format.type}</span>
              {dataset?.info.task_type && (
                <>
                  <span className="text-[var(--text-muted)]">·</span>
                  <span className="text-[var(--accent-text-soft)]">
                    {dataset.info.task_type}
                    {dataset.info.kpt_shape ? ` (${dataset.info.kpt_shape[0]} kpts)` : ''}
                  </span>
                </>
              )}
              {detail && (
                <>
                  <span className="text-[var(--text-muted)]">·</span>
                  <span className="truncate max-w-[180px]">{detail}</span>
                </>
              )}
            </>
          ) : (
            <span className="text-[var(--text-muted)]">{t('status.noWorkspace')}</span>
          )}
        </div>

        <div className="flex items-center gap-2.5 shrink-0 tabular-nums">
          {currentWorkspace && dataset ? (
            <span>
              {stats.totalImages.toLocaleString()} {t('status.imagesShort')} ·{' '}
              {stats.totalAnnotations.toLocaleString()} {t('status.annotationsShort')} ·{' '}
              {!activeOp && !loading && t('status.ready') + ' (F5)'}
            </span>
          ) : (
            <span className="text-[var(--text-muted)]">{t('status.ready')}</span>
          )}

          <button
            type="button"
            onClick={() => setDrawerOpen((v) => !v)}
            title={t('status.logs')}
            aria-label={`${t('status.logs')} (${logs.length})`}
            aria-expanded={drawerOpen}
            className="hover:text-[var(--text)] flex items-center gap-1 transition-colors"
          >
            <Terminal size={12} strokeWidth={1.75} />
            <span>
              {t('status.logs')} ({logs.length})
            </span>
          </button>
        </div>
      </footer>
    </>
  );
}
