import { Link } from 'react-router-dom';
import { FileArchive, FolderOpen } from 'lucide-react';
import { useShellHeader } from '../hooks/useShellHeader';
import { useI18n } from '../i18n';

export default function EmptyWorkspaceState() {
  const { openDatasetFolder, openDatasetFile } = useShellHeader();
  const { t } = useI18n();

  return (
    <div className="h-full w-full flex items-center justify-center p-6">
      <div className="max-w-md w-full p-6 flex flex-col items-center text-center">
        <div className="h-10 w-10 rounded-[6px] bg-[var(--bg-subtle)] border border-[var(--border)] flex items-center justify-center text-[var(--accent)] mb-3">
          <FolderOpen size={20} strokeWidth={1.75} />
        </div>
        <h2 className="text-[15px] font-semibold text-[var(--text)]">
          {t('ws.requiresDatasetTitle')}
        </h2>
        <p className="mt-2 text-[12.5px] text-[var(--text-secondary)] leading-relaxed">
          {t('ws.requiresDatasetDesc')}
        </p>
        <div className="mt-5 flex flex-wrap items-center justify-center gap-2">
          <button type="button" onClick={openDatasetFolder} className="btn-primary">
            <FolderOpen size={14} strokeWidth={1.85} />
            <span>{t('ws.openDataset')}</span><kbd>Ctrl+O</kbd>
          </button>
          <button type="button" onClick={openDatasetFile} className="btn-secondary">
            <FileArchive size={14} strokeWidth={1.75} />
            <span>{t('ws.openFile')}</span>
          </button>
          <Link className="btn-subtle" to="/home">{t('nav.home')}</Link>
        </div>
      </div>
    </div>
  );
}
