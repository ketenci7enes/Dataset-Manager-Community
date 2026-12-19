import { useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import {
  ArrowLeftRight,
  Trash2,
  House,
  Layers3,
  FolderPen,
  FolderOpen,
  Images,
  LayoutDashboard,
  LucideIcon,
  Merge,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  SlidersHorizontal,
  Split,
} from 'lucide-react';
import { useWorkspace } from '../hooks/useWorkspace';
import { useI18n } from '../i18n';

const SIDEBAR_COLLAPSED_KEY = 'dataset-manager-sidebar-collapsed';

interface NavItem {
  to: string;
  key: string;
  icon: LucideIcon;
  shortcut: string;
}

interface NavGroup {
  labelKey: string;
  items: NavItem[];
}

export const NAV_GROUPS: NavGroup[] = [
  {
    labelKey: 'nav.group.inspect',
    items: [
      { to: '/dashboard', key: 'nav.dashboard', icon: LayoutDashboard, shortcut: 'Ctrl+1' },
      { to: '/explorer', key: 'nav.explorer', icon: Images, shortcut: 'Ctrl+2' },
    ],
  },
  {
    labelKey: 'nav.group.prepare',
    items: [
      { to: '/converter', key: 'nav.converter', icon: ArrowLeftRight, shortcut: 'Ctrl+3' },
      { to: '/splitter', key: 'nav.splitter', icon: Split, shortcut: 'Ctrl+4' },
      { to: '/augment', key: 'nav.augment', icon: SlidersHorizontal, shortcut: 'Ctrl+5' },
      { to: '/organizer', key: 'nav.organizer', icon: FolderPen, shortcut: 'Ctrl+6' },
      { to: '/mixer', key: 'nav.mixer', icon: Merge, shortcut: 'Ctrl+7' },
    ],
  },
];

export const SHORTCUT_ROUTES: string[] = NAV_GROUPS.flatMap((group) => group.items.map((item) => item.to));

function readInitialCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === 'true';
  } catch {
    return false;
  }
}

export default function Sidebar({ batches }: { batches: number }) {
  const location = useLocation();
  const navigate = useNavigate();
  const { currentWorkspace, workspaces, setCurrentWorkspace } = useWorkspace();

  const { t } = useI18n();
  const [collapsed, setCollapsed] = useState<boolean>(readInitialCollapsed);

  const toggleCollapsed = () => {
    setCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(next));
      } catch {
        return next;
      }
      return next;
    });
  };

  const home = location.pathname === '/' || location.pathname === '/home';
  const collapseLabel = t(collapsed ? 'nav.expand' : 'nav.collapse');
  return (
    <aside className={collapsed ? 'rail rail-mini' : 'rail'}>
      <div className="brand-row">
        {!collapsed && (
          <button className="brand" onClick={() => navigate('/home')}>
            <Layers3 size={15} />
            Dataset Manager
          </button>
        )}
        <button className="icon-btn" onClick={toggleCollapsed} title={collapseLabel} aria-label={collapseLabel}>
          {collapsed ? <PanelLeftOpen size={17} /> : <PanelLeftClose size={17} />}
        </button>
      </div>
      <nav aria-label={t('nav.mainNavigation')}>
        <div className="rail-switch">
          <button
            aria-label={t('nav.home')}
            className="rail-link"
            aria-current={home ? 'page' : undefined}
            title={t('nav.home')}
            onClick={() => navigate('/home')}
          >
            <House />
          </button>
          {!workspaces.length && !collapsed && (
            <span className="truncate text-muted">{t('status.noWorkspace')}</span>
          )}
          {workspaces.length > 0 &&
            (collapsed ? (
              <button className="rail-link" title={t('ws.select')} onClick={toggleCollapsed}>
                <FolderOpen />
              </button>
            ) : (
              <div className="rail-source">
                <select
                  aria-label={t('ws.select')}
                  title={currentWorkspace?.path ?? t('ws.select')}
                  value={currentWorkspace?.id || ''}
                  onChange={(e) => {
                    const ws = workspaces.find((item) => item.id === e.target.value);
                    if (ws) {
                      setCurrentWorkspace(ws);
                      if (home) navigate(ws.detected_format?.type === 'RawImages' ? '/explorer' : '/dashboard');
                    }
                  }}
                >
                  <option disabled value="">
                    {t('ws.select')}
                  </option>
                  {workspaces.map((ws) => (
                    <option key={ws.id} value={ws.id}>
                      {ws.name} ({ws.detected_format?.type})
                    </option>
                  ))}
                </select>
              </div>
            ))}
        </div>
        {NAV_GROUPS.map((group) => (
          <section key={group.labelKey}>
            {!collapsed && <h2>{t(group.labelKey)}</h2>}
            {group.items.map(({ to, icon: Icon, key, shortcut }) => (
              <button
                key={to}
                className="rail-link"
                aria-current={location.pathname === to ? 'page' : undefined}
                aria-label={t(key)}
                title={t(key) + ' (' + shortcut + ')'}
                onClick={() => navigate(to)}
              >
                <Icon />
                {!collapsed && (
                  <>
                    <span>{t(key)}</span>
                    <kbd>{shortcut}</kbd>
                  </>
                )}
              </button>
            ))}
          </section>
        ))}
      </nav>
      <div className="rail-tools">
        <button
          className="rail-link"
          title={t('nav.settings')}
          aria-current={location.pathname === '/settings' ? 'page' : undefined}
          onClick={() => navigate('/settings')}
        >
          <Settings />
          {!collapsed && <span>{t('nav.settings')}</span>}
        </button>
        {batches > 0 && (
          <button
            className="icon-btn"
            aria-label={t('wb.trash')}
            title={t('wb.trash') + ' (' + batches + ')'}
            onClick={() => window.dispatchEvent(new Event('dm:trash'))}
          >
            <Trash2 size={14} />
            {!collapsed && <small>{batches}</small>}
          </button>
        )}
      </div>
    </aside>
  );
}
