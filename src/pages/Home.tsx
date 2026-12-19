import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { invoke } from '@tauri-apps/api/core';
import { ArrowUpRight, ChevronRight, FileArchive, Folder, FolderOpen, History, Loader2, Database } from 'lucide-react';
import { useWorkspace } from '../hooks/useWorkspace';
import { useShellHeader } from '../hooks/useShellHeader';
import ErrorBanner from '../components/ErrorBanner';
import { useI18n } from '../i18n';

const SUPPORTED_FORMATS = [
  'YOLO',
  'data.yaml',
  'ZIP',
  'COCO',
  'Parquet / Arrow',
  'Pascal VOC',
  'Label Studio',
  'TFRecord',
];

export default function Home() {
  const { workspaces, setCurrentWorkspace } = useWorkspace();
  const { openDatasetFolder, openDatasetFile, openDatasetPath } = useShellHeader();
  const { t } = useI18n();
  const navigate = useNavigate();
  const [creatingSample, setCreatingSample] = useState(false);
  const [sampleError, setSampleError] = useState<unknown>(null);

  const handleTrySample = async () => {
    setCreatingSample(true);
    setSampleError(null);
    try {
      const samplePath = await invoke<string>('create_sample_dataset');
      await openDatasetPath(samplePath);
    } catch (err) {
      setSampleError(err);
    } finally {
      setCreatingSample(false);
    }
  };

  return (
    <div className="landing">
      <section className="welcome">
        <img src="/vista.svg" alt="" draggable={false}/>
        <div className="welcome-copy">
          <h2>{t('start.title')}</h2>
          <p>{t('start.hint')}</p>
          <div className="welcome-actions">
            <button className="btn-primary" onClick={openDatasetFolder}><FolderOpen/>{t('ws.openDataset')}</button>
            <button className="btn-secondary" onClick={openDatasetFile}><FileArchive/>{t('ws.openFile')}</button>
          </div>
        </div>
      </section>
      <div className="launch-grid">
        <button className="launch panel" disabled={creatingSample} onClick={handleTrySample}>
          <i>{creatingSample ? <Loader2 className="animate-spin"/> : <Database/>}</i>
          <span><strong>{t(creatingSample ? 'home.creatingSample' : 'home.trySample')}</strong><small>{t('start.sample')}</small></span>
          <ChevronRight/>
        </button>
      </div>
      {sampleError !== null && <ErrorBanner error={sampleError}/>}
      <section className="recents">
        <h2><History size={17}/>{t('home.recentWorkspaces')}</h2>
        {workspaces.length ? <div className="panel">
          {workspaces.slice(0,5).map(ws =>
            <button className="recent" key={ws.id} title={ws.path} onClick={() => {
              setCurrentWorkspace(ws);
              navigate(ws.detected_format?.type === 'RawImages' ? '/explorer' : '/dashboard');
            }}>
              <Folder size={18}/>
              <span><strong>{ws.name}</strong><small>{ws.path}</small></span>
              <span className="chip">{ws.detected_format?.type || t('home.unknown')}</span><ArrowUpRight size={15}/>
            </button>)}
        </div> : <div className="empty-history"><Folder size={18}/>{t('start.empty')}</div>}
      </section>
      <div className="formats"><strong>{t('home.supportedFormats')}</strong>
        {SUPPORTED_FORMATS.map(fmt => <span key={fmt}>{fmt}</span>)}
      </div>
    </div>
  );
}
