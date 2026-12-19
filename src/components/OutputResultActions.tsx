import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Check, Copy, ExternalLink, FolderOpen } from 'lucide-react';
import { useShellHeader } from '../hooks/useShellHeader';
import { useI18n } from '../i18n';

function useCopyWithReset(delayMs = 1800) {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const copy = useCallback(
    async (value: string) => {
      try {
        await navigator.clipboard.writeText(value);
        setCopied(true);
        if (timerRef.current !== null) {
          window.clearTimeout(timerRef.current);
        }
        timerRef.current = window.setTimeout(() => {
          setCopied(false);
          timerRef.current = null;
        }, delayMs);
      } catch {
      }
    },
    [delayMs],
  );

  return { copied, copy };
}

export function OutputResultActions({ outputPath }: { outputPath?: string }) {
  const { openDatasetPath } = useShellHeader();
  const { t } = useI18n();
  const { copied, copy } = useCopyWithReset(1800);

  if (!outputPath || !outputPath.trim()) {
    return null;
  }

  return (
    <div className="flex items-center gap-1.5 flex-wrap">
      <button
        type="button"
        onClick={() => {
          void openDatasetPath(outputPath);
        }}
        className="btn-secondary h-[26px] px-2 text-[11.5px]"
      >
        <FolderOpen size={12.5} strokeWidth={1.75} />
        <span>{t('common.openAsDataset')}</span>
      </button>
      <button
        type="button"
        onClick={() => {
          invoke('reveal_in_folder', { path: outputPath }).catch(() => {});
        }}
        className="btn-secondary h-[26px] px-2 text-[11.5px]"
      >
        <ExternalLink size={12.5} strokeWidth={1.75} />
        <span>{t('common.showInFolder')}</span>
      </button>
      <button
        type="button"
        onClick={() => {
          void copy(outputPath);
        }}
        className="btn-secondary h-[26px] px-2 text-[11.5px]"
      >
        {copied ? (
          <Check size={12.5} strokeWidth={1.75} />
        ) : (
          <Copy size={12.5} strokeWidth={1.75} />
        )}
        <span>{copied ? t('common.copied') : t('common.copy')}</span>
      </button>
    </div>
  );
}

export function CopyErrorButton({ text }: { text: string }) {
  const { t } = useI18n();
  const { copied, copy } = useCopyWithReset(1800);

  return (
    <button
      type="button"
      onClick={() => {
        void copy(text);
      }}
      className="btn-secondary h-[24px] px-2 text-[11px] shrink-0"
    >
      {copied ? (
        <Check size={12} strokeWidth={1.75} />
      ) : (
        <Copy size={12} strokeWidth={1.75} />
      )}
      <span>{copied ? t('common.copied') : t('common.copy')}</span>
    </button>
  );
}
