import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { CheckCircle2, X } from 'lucide-react';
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
    } catch {}
  };

  const steps = [
    {
      key: 'health',
      label: t('dash.guide.stepHealth'),
      done: hasHealthReport,
      onClick: onRunHealth,
    },
    {
      key: 'quality',
      label: t('dash.guide.stepQuality'),
      done: hasQualityReport,
      onClick: onRunQuality,
    },
    {
      key: 'inspect',
      label: t('dash.guide.stepInspect'),
      done: false,
      onClick: () => navigate('/explorer'),
    },
    {
      key: 'split',
      label: t('dash.guide.stepSplit'),
      done: false,
      onClick: () => navigate('/splitter'),
    },
    {
      key: 'export',
      label: t('dash.guide.stepExport'),
      done: false,
      onClick: () => navigate('/converter'),
    },
  ];

  return (
    <section className="workflow" aria-label={t('dash.guide.title')}>
      <div>
        {steps.map((step) => (
          <button key={step.key} onClick={step.onClick}>
            {step.done && <CheckCircle2 size={13} className="text-success" />}
            {step.label}
          </button>
        ))}
      </div>
      <button
        className="icon-btn"
        onClick={handleDismiss}
        aria-label={t('dash.guide.dismiss')}
        title={t('dash.guide.dismiss')}
      >
        <X size={14} />
      </button>
    </section>
  );
}
