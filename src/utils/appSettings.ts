export type UiScale = 90 | 100 | 110 | 125;

export const UI_SCALES: readonly UiScale[] = [90, 100, 110, 125];

export interface AppSettings {
  defaultExportDir: string;
  lsFromName: string;
  lsToName: string;
  organizerTemplate: string;
  organizerClassFolders: boolean;
  augmentSeed: number;
  uiScale: UiScale;
}

const SETTINGS_KEY = 'dataset-manager-settings';

const DEFAULTS: AppSettings = {
  defaultExportDir: '',
  lsFromName: 'label',
  lsToName: 'image',
  organizerTemplate: '{class}_{index:06d}{ext}',
  organizerClassFolders: true,
  augmentSeed: 42,
  uiScale: 100,
};

export function applyUiScale(scale: UiScale): void {
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY) || '{}');
    localStorage.setItem(SETTINGS_KEY, JSON.stringify({ ...saved, uiScale: scale }));
  } catch {}
  window.dispatchEvent(new CustomEvent('dm:scale', { detail: scale }));
  (document.documentElement.style as CSSStyleDeclaration & { zoom?: string }).zoom = `${scale}%`;
}

export function readAppSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (!raw) return { ...DEFAULTS };
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return { ...DEFAULTS };
    return {
      defaultExportDir: typeof parsed.defaultExportDir === 'string' ? parsed.defaultExportDir : DEFAULTS.defaultExportDir,
      lsFromName: typeof parsed.lsFromName === 'string' && parsed.lsFromName.trim() ? parsed.lsFromName : DEFAULTS.lsFromName,
      lsToName: typeof parsed.lsToName === 'string' && parsed.lsToName.trim() ? parsed.lsToName : DEFAULTS.lsToName,
      organizerTemplate:
        typeof parsed.organizerTemplate === 'string' && parsed.organizerTemplate.trim()
          ? parsed.organizerTemplate
          : DEFAULTS.organizerTemplate,
      organizerClassFolders:
        typeof parsed.organizerClassFolders === 'boolean' ? parsed.organizerClassFolders : DEFAULTS.organizerClassFolders,
      augmentSeed:
        typeof parsed.augmentSeed === 'number' && Number.isFinite(parsed.augmentSeed) && parsed.augmentSeed >= 0
          ? parsed.augmentSeed
          : DEFAULTS.augmentSeed,
      uiScale:
        parsed.uiScale === 90 || parsed.uiScale === 100 || parsed.uiScale === 110 || parsed.uiScale === 125
          ? parsed.uiScale
          : DEFAULTS.uiScale,
    };
  } catch {
    return { ...DEFAULTS };
  }
}

export function uiZoom() {
  return Number(getComputedStyle(document.documentElement).getPropertyValue('zoom')) || 1;
}
