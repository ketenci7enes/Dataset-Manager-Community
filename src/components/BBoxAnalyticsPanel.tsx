import { useMemo, useState } from 'react';
import { BarChart3, Info } from 'lucide-react';
import { useI18n } from '../i18n';
import { UnifiedDataset } from '../types/dataset';

interface BBoxAnalyticsPanelProps {
  dataset: UnifiedDataset;
}

const GRID_SIZE = 20;
const CELL_SIZE = 200 / GRID_SIZE;

function getHeatmapFill(count: number, maxCount: number): string {
  if (count <= 0 || maxCount <= 0) {
    return 'transparent';
  }
  const intensity = Math.min(1, Math.max(0, count / maxCount));
  return 'rgb(var(--rgb-accent) / ' + (0.12 + 0.88 * Math.sqrt(intensity)).toFixed(3) + ')';
}

export default function BBoxAnalyticsPanel({ dataset }: BBoxAnalyticsPanelProps) {
  const { t } = useI18n();
  const [selectedClass, setSelectedClass] = useState<string>('all');

  const effectiveClass = useMemo(() => {
    if (selectedClass === 'all') return 'all';
    const exists = dataset.categories.some((cat) => String(cat.id) === selectedClass);
    return exists ? selectedClass : 'all';
  }, [dataset.categories, selectedClass]);

  const analytics = useMemo(() => {
    const filterAll = effectiveClass === 'all';
    const targetCategoryId = filterAll ? -1 : Number(effectiveClass);

    let smallCount = 0;
    let mediumCount = 0;
    let largeCount = 0;

    let tallCount = 0;
    let squareCount = 0;
    let wideCount = 0;
    const ratios: number[] = [];

    const heatmapGrid = new Array<number>(GRID_SIZE * GRID_SIZE).fill(0);
    let maxCellCount = 0;
    let heatmapTotal = 0;

    for (const img of dataset.images) {
      const hasValidDims = img.width > 0 && img.height > 0;
      for (const ann of img.annotations) {
        if (!filterAll && ann.category_id !== targetCategoryId) {
          continue;
        }

        const area =
          Number.isFinite(ann.area) && ann.area > 0
            ? ann.area
            : Math.max(0, ann.bbox.width) * Math.max(0, ann.bbox.height);

        if (area < 1024) {
          smallCount += 1;
        } else if (area < 9216) {
          mediumCount += 1;
        } else {
          largeCount += 1;
        }

        if (ann.bbox.width > 0 && ann.bbox.height > 0) {
          const ratio = ann.bbox.width / ann.bbox.height;
          if (Number.isFinite(ratio) && ratio > 0) {
            ratios.push(ratio);
            if (ratio < 0.67) {
              tallCount += 1;
            } else if (ratio <= 1.5) {
              squareCount += 1;
            } else {
              wideCount += 1;
            }
          }
        }

        if (hasValidDims) {
          const cx = Math.min(1, Math.max(0, (ann.bbox.x + ann.bbox.width / 2) / img.width));
          const cy = Math.min(1, Math.max(0, (ann.bbox.y + ann.bbox.height / 2) / img.height));
          const col = Math.min(GRID_SIZE - 1, Math.max(0, Math.floor(cx * GRID_SIZE)));
          const row = Math.min(GRID_SIZE - 1, Math.max(0, Math.floor(cy * GRID_SIZE)));
          const idx = row * GRID_SIZE + col;
          const nextVal = heatmapGrid[idx] + 1;
          heatmapGrid[idx] = nextVal;
          heatmapTotal += 1;
          if (nextVal > maxCellCount) {
            maxCellCount = nextVal;
          }
        }
      }
    }

    const totalSize = smallCount + mediumCount + largeCount;
    const smallPct = totalSize > 0 ? (smallCount / totalSize) * 100 : 0;
    const mediumPct = totalSize > 0 ? (mediumCount / totalSize) * 100 : 0;
    const largePct = totalSize > 0 ? (largeCount / totalSize) * 100 : 0;

    const totalAspect = tallCount + squareCount + wideCount;
    const tallPct = totalAspect > 0 ? (tallCount / totalAspect) * 100 : 0;
    const squarePct = totalAspect > 0 ? (squareCount / totalAspect) * 100 : 0;
    const widePct = totalAspect > 0 ? (wideCount / totalAspect) * 100 : 0;

    let medianRatio = 0;
    if (ratios.length > 0) {
      ratios.sort((a, b) => a - b);
      const mid = Math.floor(ratios.length / 2);
      medianRatio =
        ratios.length % 2 === 1 ? ratios[mid] : (ratios[mid - 1] + ratios[mid]) / 2;
    }

    return {
      totalSize,
      smallCount,
      mediumCount,
      largeCount,
      smallPct,
      mediumPct,
      largePct,
      totalAspect,
      tallCount,
      squareCount,
      wideCount,
      tallPct,
      squarePct,
      widePct,
      medianRatio,
      heatmapGrid,
      maxCellCount,
      heatmapTotal,
    };
  }, [dataset.images, effectiveClass]);

  const sizeSegments = [
    {
      key: 'small',
      label: t('dash.bbox.small'),
      count: analytics.smallCount,
      pct: analytics.smallPct,
      color: 'var(--accent)',
    },
    {
      key: 'medium',
      label: t('dash.bbox.medium'),
      count: analytics.mediumCount,
      pct: analytics.mediumPct,
      color: 'var(--text-muted)',
    },
    {
      key: 'large',
      label: t('dash.bbox.large'),
      count: analytics.largeCount,
      pct: analytics.largePct,
      color: 'var(--text-secondary)',
    },
  ];

  const aspectBars = [
    {
      key: 'tall',
      label: t('dash.bbox.tall'),
      count: analytics.tallCount,
      pct: analytics.tallPct,
      color: 'var(--text-secondary)',
    },
    {
      key: 'square',
      label: t('dash.bbox.square'),
      count: analytics.squareCount,
      pct: analytics.squarePct,
      color: 'var(--accent)',
    },
    {
      key: 'wide',
      label: t('dash.bbox.wide'),
      count: analytics.wideCount,
      pct: analytics.widePct,
      color: 'var(--text-muted)',
    },
  ];

  return (
    <section className="panel overflow-hidden">
      <div className="panel-head flex-wrap">
        <div className="flex items-center gap-2 min-w-0">
          <BarChart3 size={15} strokeWidth={1.75} className="text-[var(--text-muted)] shrink-0" />
          <h2 className="text-[13px] font-semibold text-[var(--text)] truncate">
            {t('dash.bbox.title')}
          </h2>
        </div>

        <select
          value={effectiveClass}
          onChange={(e) => setSelectedClass(e.target.value)}
          className="input h-[28px] text-[12px] min-w-[140px] max-w-[220px]"
          aria-label={t('dash.bbox.allClasses')}
        >
          <option value="all">{t('dash.bbox.allClasses')}</option>
          {dataset.categories.map((cat) => (
            <option key={cat.id} value={String(cat.id)}>
              {cat.name}
            </option>
          ))}
        </select>
      </div>

      <div className="box-stats">
        <div className="p-3 rounded-[5px] bg-[var(--bg-subtle)] border border-[var(--border)] flex flex-col justify-between gap-3">
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-[12px] font-semibold text-[var(--text)]">
                {t('dash.bbox.sizeDist')}
              </h3>
              <span className="chip mono-num">{analytics.totalSize.toLocaleString()}</span>
            </div>

            <div className="h-3 w-full rounded-[3px] bg-[var(--surface)] border border-[var(--border)] overflow-hidden flex">
              {analytics.totalSize > 0 &&
                sizeSegments.map((seg) =>
                  seg.pct > 0 ? (
                    <div
                      key={seg.key}
                      style={{
                        width: `${seg.pct}%`,
                        backgroundColor: seg.color,
                      }}
                      title={`${seg.label}: ${seg.count.toLocaleString()} (${seg.pct.toFixed(1)}%)`}
                      className="h-full transition-all duration-200"
                    />
                  ) : null
                )}
            </div>

            <div className="space-y-1.5">
              {sizeSegments.map((seg) => (
                <div
                  key={seg.key}
                  className="flex items-center justify-between gap-2 text-[12px]"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <span
                      className="w-2 h-2 rounded-[2px] shrink-0"
                      style={{ backgroundColor: seg.color }}
                    />
                    <span className="text-[var(--text-secondary)] truncate">{seg.label}</span>
                  </div>
                  <div className="flex items-center gap-2 shrink-0 mono-num">
                    <span className="text-[var(--text)] font-medium">
                      {seg.count.toLocaleString()}
                    </span>
                    <span className="text-[var(--text-muted)] w-12 text-right">
                      {`${seg.pct.toFixed(1)}%`}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          </div>

          {analytics.totalSize > 0 && analytics.smallPct >= 40 && (
            <div className="px-2.5 py-2 rounded-[4px] bg-[var(--warning-bg)] border border-[var(--warning-border)] flex items-start gap-2 text-[11.5px] text-[var(--text)] leading-snug">
              <Info size={13} strokeWidth={1.75} className="text-[var(--warning)] shrink-0 mt-0.5" />
              <span>{t('dash.bbox.smallTip')}</span>
            </div>
          )}
        </div>

        <div className="p-3 rounded-[5px] bg-[var(--bg-subtle)] border border-[var(--border)] flex flex-col justify-between gap-3">
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-[12px] font-semibold text-[var(--text)]">
                {t('dash.bbox.aspectRatio')}
              </h3>
              <span className="chip mono-num">
                {t('dash.bbox.medianRatio', {
                  ratio: analytics.medianRatio.toFixed(2),
                })}
              </span>
            </div>

            <div className="space-y-2.5">
              {aspectBars.map((bar) => (
                <div key={bar.key} className="space-y-1">
                  <div className="flex items-center justify-between gap-2 text-[12px]">
                    <span className="text-[var(--text-secondary)] truncate">{bar.label}</span>
                    <div className="flex items-center gap-2 shrink-0 mono-num">
                      <span className="text-[var(--text)] font-medium">
                        {bar.count.toLocaleString()}
                      </span>
                      <span className="text-[var(--text-muted)] w-12 text-right">
                        {`${bar.pct.toFixed(1)}%`}
                      </span>
                    </div>
                  </div>
                  <div className="h-2 w-full rounded-[3px] bg-[var(--surface)] border border-[var(--border)] overflow-hidden">
                    <div
                      className="h-full rounded-[2px] transition-all duration-200"
                      style={{
                        width: `${bar.pct}%`,
                        backgroundColor: bar.color,
                      }}
                    />
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)] pt-1 border-t border-[var(--border)]">
            <span>{t('dash.bbox.tall')}</span>
            <span>{t('dash.bbox.square')}</span>
            <span>{t('dash.bbox.wide')}</span>
          </div>
        </div>

        <div className="p-3 rounded-[5px] bg-[var(--bg-subtle)] border border-[var(--border)] flex flex-col justify-between gap-2.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[12px] font-semibold text-[var(--text)]">
              {t('dash.bbox.heatmap')}
            </h3>
            <span className="chip mono-num">{analytics.heatmapTotal.toLocaleString()}</span>
          </div>

          <div className="w-full aspect-[4/3] rounded-[4px] bg-[var(--surface)] border border-[var(--border)] overflow-hidden relative">
            <svg
              viewBox="0 0 200 200"
              preserveAspectRatio="none"
              className="w-full h-full block"
              role="img"
              aria-label={t('dash.bbox.heatmap')}
            >
              {Array.from({ length: GRID_SIZE - 1 }, (_, i) => {
                const pos = (i + 1) * CELL_SIZE;
                return (
                  <g key={`grid-${i}`}>
                    <line
                      x1={pos}
                      y1={0}
                      x2={pos}
                      y2={200}
                      stroke="var(--border)"
                      strokeWidth={i === 9 ? 0.65 : 0.3}
                    />
                    <line
                      x1={0}
                      y1={pos}
                      x2={200}
                      y2={pos}
                      stroke="var(--border)"
                      strokeWidth={i === 9 ? 0.65 : 0.3}
                    />
                  </g>
                );
              })}

              {analytics.heatmapGrid.map((count, idx) => {
                const row = Math.floor(idx / GRID_SIZE);
                const col = idx % GRID_SIZE;
                const xStart = col * 5;
                const xEnd = (col + 1) * 5;
                const yStart = row * 5;
                const yEnd = (row + 1) * 5;
                return (
                  <rect
                    key={idx}
                    x={col * CELL_SIZE}
                    y={row * CELL_SIZE}
                    width={CELL_SIZE}
                    height={CELL_SIZE}
                    fill={getHeatmapFill(count, analytics.maxCellCount)}
                  >
                    <title>{`X ${xStart}–${xEnd}%, Y ${yStart}–${yEnd}%: ${count.toLocaleString()}`}</title>
                  </rect>
                );
              })}
            </svg>
          </div>

          <p className="text-[11px] text-[var(--text-muted)] leading-snug">
            {t('dash.bbox.heatmapHint')}
          </p>
        </div>
      </div>
    </section>
  );
}
