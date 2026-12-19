import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { HashRouter, Routes, Route, Navigate, useLocation, useNavigate } from 'react-router-dom';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { FolderOpen, Loader2 } from 'lucide-react';
import Home from './pages/Home';
import Sidebar, { SHORTCUT_ROUTES } from './components/Sidebar';
import TopBar from './components/TopBar';
import OperationProgressBar from './components/OperationProgressBar';
import StatusBar from './components/StatusBar';
import LiveAnnouncer from './components/LiveAnnouncer';
import UndoToast from './components/UndoToast';
import EmptyWorkspaceState from './components/EmptyWorkspaceState';
import { ThemeProvider } from './hooks/useTheme';
import { WorkspaceProvider, useWorkspace } from './hooks/useWorkspace';
import { DatasetProvider, useDataset } from './hooks/useDataset';
import { OperationStatusProvider, useOperationStatus } from './hooks/useOperationStatus';
import { ShellHeaderProvider, useShellHeader } from './hooks/useShellHeader';
import { I18nProvider, useI18n } from './i18n';

const Dashboard = lazy(() => import('./pages/Dashboard'));
const Explorer = lazy(() => import('./pages/Explorer'));
const Converter = lazy(() => import('./pages/Converter'));
const Organizer = lazy(() => import('./pages/Organizer'));
const Mixer = lazy(() => import('./pages/Mixer'));
const Augment = lazy(() => import('./pages/Augment'));
const Splitter = lazy(() => import('./pages/Splitter'));
const Settings = lazy(() => import('./pages/Settings'));

function WorkspaceShell() {
  const { currentWorkspace } = useWorkspace();
  return (
    <DatasetProvider key={currentWorkspace?.path}>
      <ShellHeaderProvider>
        <AppShell />
      </ShellHeaderProvider>
    </DatasetProvider>
  );
}

function AppShell() {
  const { currentWorkspace } = useWorkspace();
  const { trashHistory } = useOperationStatus();
  const { scanWorkspace } = useDataset();
  const { openDatasetFolder, openDatasetPath } = useShellHeader();
  const { t } = useI18n();
  const location = useLocation();
  const navigate = useNavigate();
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const pathnameRef = useRef(location.pathname);
  const workspacePath = currentWorkspace?.path;

  useEffect(() => {
    if (workspacePath) scanWorkspace(workspacePath, { emitProgress: true });
  }, [workspacePath, scanWorkspace]);

  useEffect(() => {
    pathnameRef.current = location.pathname;
  }, [location.pathname]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        window.dispatchEvent(new CustomEvent('dm:escape'));
        return;
      }

      if (document.querySelector('[aria-modal=true]')) return;
      if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
        const action = document.querySelector<HTMLButtonElement>('main .run-row .btn-primary:not(:disabled)');
        if (action) {
          e.preventDefault();
          action.click();
        }
        return;
      }
      const hasMod = e.ctrlKey || e.metaKey;
      if (hasMod && !e.shiftKey && e.key.toLowerCase() === 'o') {
        e.preventDefault();
        openDatasetFolder();
        return;
      }

      if (e.key === 'F5' || (hasMod && !e.shiftKey && e.key.toLowerCase() === 'r')) {
        e.preventDefault();
        if (currentWorkspace) {
          scanWorkspace(currentWorkspace.path, { emitProgress: true });
        }
        return;
      }

      if ((hasMod || e.altKey) && !e.shiftKey && e.key >= '1' && e.key <= '9') {
        e.preventDefault();
        const idx = Number(e.key) - 1;
        if (SHORTCUT_ROUTES[idx]) {
          navigate(SHORTCUT_ROUTES[idx]);
        }
      } else if ((hasMod || e.altKey) && !e.shiftKey && e.key === '0') {
        e.preventDefault();
        if (SHORTCUT_ROUTES[9]) {
          navigate(SHORTCUT_ROUTES[9]);
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [currentWorkspace, navigate, openDatasetFolder, scanWorkspace]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];

    const registerTauriListeners = async () => {
      try {
        const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === 'enter' || event.payload.type === 'over') {
            setIsDraggingOver(true);
          } else if (event.payload.type === 'leave') {
            setIsDraggingOver(false);
          } else if (event.payload.type === 'drop') {
            setIsDraggingOver(false);
            const paths = Array.isArray(event.payload.paths) ? event.payload.paths : [];
            if (paths.length === 0) return;
            if (pathnameRef.current === '/mixer') {
              window.dispatchEvent(new CustomEvent('dm:mixer-drop', { detail: { paths } }));
            } else {
              openDatasetPath(paths[0]).catch((err) => {
                console.error('Failed to open dropped path:', err);
              });
            }
          }
        });
        if (disposed) {
          unlisten();
        } else {
          unlisteners.push(unlisten);
        }
      } catch {
        return;
      }
    };

    registerTauriListeners();

    const onDragOver = (e: DragEvent) => {
      e.preventDefault();
      setIsDraggingOver(true);
    };

    const onDragLeave = (e: DragEvent) => {
      if (e.relatedTarget === null) {
        setIsDraggingOver(false);
      }
    };

    const onDrop = (e: DragEvent) => {
      e.preventDefault();
      setIsDraggingOver(false);
    };

    window.addEventListener('dragover', onDragOver);
    window.addEventListener('dragleave', onDragLeave);
    window.addEventListener('drop', onDrop);

    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
      window.removeEventListener('dragover', onDragOver);
      window.removeEventListener('dragleave', onDragLeave);
      window.removeEventListener('drop', onDrop);
    };
  }, [openDatasetPath]);

  return (
    <div className="h-full w-full flex flex-col overflow-hidden bg-[var(--bg)] text-[var(--text)]">
      {isDraggingOver && (
        <div className="fixed inset-2 z-50 pointer-events-none border border-dashed border-[var(--accent)] bg-bg/90 flex items-center justify-center">
          <div className="flex flex-col items-center gap-2 text-center px-6">
            <FolderOpen size={22} className="text-[var(--accent)]" />
            <span className="text-[13px] font-medium text-[var(--text)]">
              {location.pathname === '/mixer' ? t('ws.dropOverlayMixer') : t('ws.dropOverlay')}
            </span>
          </div>
        </div>
      )}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        <Sidebar batches={trashHistory.length} />
        <div className="workspace flex-1 min-w-0 flex flex-col overflow-hidden">
          <TopBar />
          <main key={location.pathname} data-page={location.pathname} className="flex-1 min-h-0 overflow-auto">
            <Suspense fallback={<Loader2 aria-label={t('op.inProgress')} className="mx-auto my-12 animate-spin" />}>
              <Routes>
                <Route path="/mixer" element={<Mixer />} />
                <Route path="/settings" element={<Settings />} />
                <Route path="/home" element={<Home />} />
                <Route
                  path="/dashboard"
                  element={currentWorkspace ? <Dashboard /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="/explorer"
                  element={currentWorkspace ? <Explorer /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="/converter"
                  element={currentWorkspace ? <Converter /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="/organizer"
                  element={currentWorkspace ? <Organizer /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="/augment"
                  element={currentWorkspace ? <Augment /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="/splitter"
                  element={currentWorkspace ? <Splitter /> : <EmptyWorkspaceState />}
                />
                <Route
                  path="*"
                  element={currentWorkspace ? <Navigate to="/dashboard" replace /> : <Home />}
                />
              </Routes>
            </Suspense>
          </main>
        </div>
      </div>
      <OperationProgressBar />
      <StatusBar />
      <UndoToast />
      <LiveAnnouncer />
    </div>
  );
}

function App() {
  return (
    <ThemeProvider>
      <I18nProvider>
        <WorkspaceProvider>
          <OperationStatusProvider>
            <HashRouter>
              <WorkspaceShell />
            </HashRouter>
          </OperationStatusProvider>
        </WorkspaceProvider>
      </I18nProvider>
    </ThemeProvider>
  );
}

export default App;
