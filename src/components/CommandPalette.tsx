import { useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { Search } from 'lucide-react';
import { NAV_GROUPS } from './Sidebar';
import Dialog from './Dialog';
import { useI18n } from '../i18n';
import { useShellHeader } from '../hooks/useShellHeader';
import { useTheme } from '../hooks/useTheme';
import { useWorkspace } from '../hooks/useWorkspace';
import { useDataset } from '../hooks/useDataset';
import { UI_SCALES, applyUiScale } from '../utils/appSettings';

function matches(text: string, query: string, lang: string) {
  const source = text.toLocaleLowerCase(lang);
  let i = 0;
  for (const c of query.toLocaleLowerCase(lang).replace(/\s/g, '')) {
    i = source.indexOf(c, i);
    if (i < 0) return false;
    i++;
  }
  return true;
}

export default function CommandPalette({ onClose }: { onClose: () => void }) {
  const { t, lang } = useI18n();
  const { openDatasetFolder, openDatasetFile } = useShellHeader();
  const { currentWorkspace, workspaces, setCurrentWorkspace } = useWorkspace();
  const { scanWorkspace } = useDataset();
  const { setMode, resolved } = useTheme();
  const navigate = useNavigate();
  const [search, filter] = useState('');
  const [index, select] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const commands: { label: string; hint?: string; run: () => void }[] = [
    { label: t('ws.openDataset'), hint: 'Ctrl+O', run: openDatasetFolder },
    { label: t('ws.openFile'), run: openDatasetFile },
    ...(currentWorkspace
      ? [
          {
            label: t('ws.rescan'),
            hint: 'F5',
            run: () => scanWorkspace(currentWorkspace.path, { emitProgress: true }),
          },
          { label: t('dash.health.run'), run: () => navigate('/dashboard?run=health') },
          { label: t('dash.quality.run'), run: () => navigate('/dashboard?run=quality') },
          { label: t('wb.trash'), run: () => window.dispatchEvent(new Event('dm:trash')) },
        ]
      : []),
    ...[
      { key: 'nav.home', to: '/home', shortcut: '' },
      ...NAV_GROUPS.flatMap((g) => g.items),
      { key: 'nav.settings', to: '/settings', shortcut: '' },
    ].map((item) => ({
      label: t(item.key),
      hint: item.shortcut,
      run: () => navigate(item.to),
    })),
    ...workspaces.map((ws) => ({
      label: ws.name,
      hint: ws.path,
      run: () => {
        setCurrentWorkspace(ws);
        navigate(ws.detected_format?.type === 'RawImages' ? '/explorer' : '/dashboard');
      },
    })),
    {
      label: t('set.theme') + ' · ' + t(resolved === 'dark' ? 'set.theme.light' : 'set.theme.dark'),
      run: () => setMode(resolved === 'dark' ? 'light' : 'dark'),
    },
    ...UI_SCALES.map((scale) => ({
      label: t('set.uiScale') + ' · ' + scale + '%',
      run: () => applyUiScale(scale),
    })),
  ];
  const results = commands.filter((c) => matches(c.label + ' ' + (c.hint || ''), search, lang));
  const execute = (i: number) => {
    if (!results[i]) return;
    onClose();
    results[i].run();
  };
  return (
    <Dialog onClose={onClose} initialFocusRef={input} ariaLabel={t('wb.search')} panelClassName="palette">
      <label>
        <Search size={15} />
        <input
          ref={input}
          role="combobox"
          aria-controls="commands"
          aria-expanded="true"
          aria-activedescendant={results[index] ? 'cmd-' + index : undefined}
          placeholder={t('wb.search')}
          aria-label={t('wb.search')}
          value={search}
          onChange={(e) => {
            filter(e.target.value);
            select(0);
            document.getElementById('commands')?.scrollTo(0, 0);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') execute(index);
            if (!results.length || !['ArrowDown', 'ArrowUp'].includes(e.key)) return;
            e.preventDefault();
            const next = (index + (e.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length;
            select(next);
            document.getElementById('cmd-' + next)?.scrollIntoView({ block: 'nearest' });
          }}
        />
        <kbd>Esc</kbd>
      </label>
      <div id="commands" role="listbox">
        {results.map((c, i) => (
          <button
            key={i}
            id={'cmd-' + i}
            role="option"
            aria-selected={index === i}
            tabIndex={-1}
            onMouseMove={() => select(i)}
            onClick={() => execute(i)}
          >
            <span className="truncate">{c.label}</span>
            <kbd className="truncate">{c.hint}</kbd>
          </button>
        ))}
        {!results.length && <p className="p-3 text-muted">{t('wb.none')}</p>}
      </div>
    </Dialog>
  );
}
