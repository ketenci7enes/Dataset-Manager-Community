import { useEffect, useState } from 'react';
import CommandPalette from './CommandPalette';
import Dialog from './Dialog';
import { NAV_GROUPS } from './Sidebar';
import LanguageSwitcher from './LanguageSwitcher';
import ThemeToggle from './ThemeToggle';
import { useLocation } from 'react-router-dom';
import { FileArchive, FolderOpen, RefreshCw, Keyboard, Search, X } from 'lucide-react';
import { useWorkspace } from '../hooks/useWorkspace';
import { useDataset } from '../hooks/useDataset';
import { useShellHeader } from '../hooks/useShellHeader';
import { useI18n } from '../i18n';

function resolveTitleKey(pathname: string): string {
  switch (pathname) {
    case '/dashboard':
      return 'nav.dashboard';
    case '/explorer':
      return 'nav.explorer';
    case '/converter':
      return 'conv.title';
    case '/organizer':
      return 'nav.organizer';
    case '/mixer':
      return 'mix.title';
    case '/augment':
      return 'aug.title';
    case '/splitter':
      return 'split.title';
    case '/settings':
      return 'set.title';
    default:
      return 'app.title';
  }
}

export default function TopBar() {
  const location = useLocation();
  const { currentWorkspace } = useWorkspace();
  const { loading: datasetLoading, scanWorkspace } = useDataset();
  const { headerActions, openDatasetFolder, openDatasetFile } = useShellHeader();
  const { t } = useI18n();

  const [keys, setKeys] = useState(false);
  const [palette, showPalette] = useState(false);
  useEffect(() => {
    const shortcuts = (event: KeyboardEvent) => {
      if (document.querySelector('[aria-modal=true]')) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        showPalette(true);
      }
      if (event.key === '?' && !(event.target as Element)?.closest('input, textarea, [contenteditable]'))
        setKeys(true);
    };
    window.addEventListener('keydown', shortcuts);
    return () => window.removeEventListener('keydown', shortcuts);
  }, []);
  const home = location.pathname === '/' || location.pathname === '/home';
  const actions = [
    {
      label: t('ws.rescan') + ' (F5)',
      icon: RefreshCw,
      run: () => currentWorkspace && scanWorkspace(currentWorkspace.path, { emitProgress: true }),
    },
    { label: t('ws.openFile'), icon: FileArchive, run: openDatasetFile },
    { label: t('ws.openDataset') + ' (Ctrl+O)', icon: FolderOpen, run: openDatasetFolder },
  ];
  return (
    <>
      <header className="app-bar">
        <div className="bar-title">
          <h1>{t(home ? 'nav.home' : resolveTitleKey(location.pathname))}</h1>
          {!home && currentWorkspace && (
            <span title={currentWorkspace.path}>
              {currentWorkspace.name} · {currentWorkspace.detected_format.type}
            </span>
          )}
        </div>
        <button
          className="command-trigger"
          title={t('wb.search')}
          aria-label={t('wb.search')}
          onClick={() => showPalette(true)}
        >
          <Search size={14} />
          <span>{t('wb.search')}</span>
          <kbd>Ctrl+K</kbd>
        </button>
        <div className="bar-actions">
          {headerActions && <div className="page-actions">{headerActions}</div>}
          <div className="tool-group">
            {actions.map(
              ({ label, icon: Icon, run }, i) =>
                (i !== 0 || currentWorkspace) && (
                  <button
                    key={label}
                    className="icon-btn"
                    aria-label={label}
                    title={label}
                    onClick={run}
                    disabled={i === 0 && datasetLoading}
                  >
                    <Icon size={17} />
                  </button>
                )
            )}
          </div>
          <div className="tool-group">
            <button
              className="icon-btn"
              aria-label={t('nav.keys')}
              title={t('nav.keys')}
              onClick={() => setKeys(true)}
            >
              <Keyboard size={18} />
            </button>
            <ThemeToggle />
            <LanguageSwitcher compact />
          </div>
        </div>
      </header>
      {palette && <CommandPalette onClose={() => showPalette(false)} />}
      {keys && (
        <Dialog ariaLabel={t('nav.keys')} onClose={() => setKeys(false)}>
          <div className="flex items-center justify-between mb-3">
            <h2 className="font-semibold text-base">{t('nav.keys')}</h2>
            <button className="icon-btn" aria-label={t('common.close')} onClick={() => setKeys(false)}>
              <X size={16} />
            </button>
          </div>
          <div className="keys">
            {[
              { key: 'wb.search', shortcut: 'Ctrl+K' },
              { key: 'nav.keys', shortcut: '?' },
              { key: 'wb.run', shortcut: 'Ctrl+Enter' },
              { key: 'ws.openDataset', shortcut: 'Ctrl+O' },
              { key: 'ws.rescan', shortcut: 'F5 / Ctrl+R' },
              ...NAV_GROUPS.flatMap((g) => g.items),
            ].map((item) => (
              <div key={item.key}>
                {t(item.key)}
                <kbd>{item.shortcut}</kbd>
              </div>
            ))}
          </div>
        </Dialog>
      )}
    </>
  );
}
