import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Activity,
  ArrowLeftRight,
  CheckCircle2,
  Compass,
  Images,
  ScanSearch,
  Split,
  X,
} from 'lucide-react';
import { useI18n } from '../i18n';

const GUIDE_DISMISSED_KEY = 'dataset-manager-guide-dismissed';

interface WorkflowGuideBannerProps {
  hasHealthReport: boolean;
  hasQualityReport: boolean;
  onRunHealth: () => void;
  onRunQuality: () => void;
}

function readInitialDismissed(): boolean {
  try {
    return localStorage.getItem(GUIDE_DISMISSED_KEY) === 'true';
  } catch {
    return false;
  }
}

export default function WorkflowGuideBanner({
  hasHealthReport,
  hasQualityReport,
  onRunHealth,
  onRunQuality,
}: WorkflowGuideBannerProps) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [dismissed, setDismissed] = useState<boolean>(readInitialDismissed);

  if (dismissed) {
    return null;
  }

  const handleDismiss = () => {
    setDismissed(true);
    try {
      localStorage.setItem(GUIDE_DISMISSED_KEY, 'true');
    } catch {
    }
  };

  const steps = [
    {
      key: 'health',
      label: t('dash.guide.stepHealth'),
      done: hasHealthReport,
      icon: Activity,
      onClick: onRunHealth,
    },
    {
      key: 'quality',
      label: t('dash.guide.stepQuality'),
      done: hasQualityReport,
      icon: ScanSearch,
      onClick: onRunQuality,
    },
    {
      key: 'inspect',
      label: t('dash.guide.stepInspect'),
      done: false,
      icon: Images,
      onClick: () => navigate('/explorer'),
    },
    {
      key: 'split',
      label: t('dash.guide.stepSplit'),
      done: false,
      icon: Split,
      onClick: () => navigate('/splitter'),
    },
    {
      key: 'export',
      label: t('dash.guide.stepExport'),
      done: false,
      icon: ArrowLeftRight,
      onClick: () => navigate('/converter'),
    },
  ];

  return (
    <section className="panel px-3.5 py-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <Compass size={14} strokeWidth={1.75} className="text-[var(--accent)] shrink-0" />
          <h2 className="text-[12.5px] font-semibold text-[var(--text)] truncate">
            {t('dash.guide.title')}
          </h2>
        </div>
        <button
          type="button"
          onClick={handleDismiss}
          aria-label={t('dash.guide.dismiss')}
          title={t('dash.guide.dismiss')}
          className="p-1 rounded-[4px] text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--surface-hover)] transition-colors shrink-0"
        >
          <X size={13.5} strokeWidth={1.75} />
        </button>
      </div>
      <div className="flex items-center flex-wrap gap-1.5">
        {steps.map((step) => {
          const Icon = step.icon;
          return (
            <button
              key={step.key}
              type="button"
              onClick={step.onClick}
              className={`px-2.5 py-1 rounded-[4px] border text-[12px] inline-flex items-center gap-1.5 transition-colors ${
                step.done
                  ? 'border-[var(--success)]/35 bg-[var(--success-soft)] text-[var(--text)] hover:border-[var(--success)]'
                  : 'border-[var(--border)] bg-[var(--bg-subtle)] text-[var(--text-secondary)] hover:text-[var(--text)] hover:border-[var(--accent)]'
              }`}
            >
              {step.done ? (
                <CheckCircle2 size={13} strokeWidth={2} className="text-[var(--success)] shrink-0" />
              ) : (
                <Icon size={13} strokeWidth={1.75} className="text-[var(--text-muted)] shrink-0" />
              )}
              <span>{step.label}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
