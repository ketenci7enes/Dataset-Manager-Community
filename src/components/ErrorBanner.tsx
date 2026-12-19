import { AlertTriangle, RotateCw } from 'lucide-react';
import { useI18n } from '../i18n';
import { formatLocalizedError } from '../utils/errorFormat';
import { CopyErrorButton } from './OutputResultActions';

interface ErrorBannerProps {
  error: unknown;
  className?: string;
  onRetry?: () => void;
  retryLabel?: string;
}

export default function ErrorBanner({
  error,
  className = '',
  onRetry,
  retryLabel,
}: ErrorBannerProps) {
  const { t } = useI18n();
  const { message, detail } = formatLocalizedError(error, t);
  const showDetails = Boolean(detail) && detail !== message;

  return (
    <div
      role="alert"
      className={`result-fail space-y-2 text-left ${className}`.trim()}
    >
      <div className="flex items-start justify-between gap-2.5">
        <div className="flex items-start gap-2 min-w-0">
          <AlertTriangle size={14} strokeWidth={1.75} className="shrink-0 mt-0.5 text-[var(--danger)]" />
          <span className="text-[12.5px] leading-snug break-words">{message}</span>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          {onRetry && (
            <button
              type="button"
              onClick={onRetry}
              className="btn-secondary h-[24px] px-2 text-[11px] shrink-0"
            >
              <RotateCw size={12} strokeWidth={1.75} />
              <span>{retryLabel || 'Retry'}</span>
            </button>
          )}
          {detail && <CopyErrorButton text={detail} />}
        </div>
      </div>

      {showDetails && (
        <details className="text-[11.5px]">
          <summary className="cursor-pointer select-none text-[var(--text-secondary)] hover:text-[var(--text)]">
            {t('err.details')}
          </summary>
          <pre className="mt-1.5 p-2 rounded-[4px] bg-[var(--bg-subtle)] border border-[var(--border)] font-mono text-[11px] text-[var(--text-secondary)] whitespace-pre-wrap break-all">
            {detail}
          </pre>
        </details>
      )}
    </div>
  );
}
