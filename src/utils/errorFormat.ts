import { TFunc } from '../i18n';

export interface LocalizedError {
  message: string;
  detail: string;
  code: string | null;
}

const KNOWN_ERROR_CODES = [
  'path_not_found',
  'permission_denied',
  'disk_full',
  'zip_corrupt',
  'unsupported_format',
  'operation_cancelled',
  'no_active_dataset',
  'generic',
] as const;

const CODE_PATTERNS: Array<{ code: string; needles: string[] }> = [
  { code: 'operation_cancelled', needles: ['operation cancelled'] },
  { code: 'no_active_dataset', needles: ['no active dataset'] },
  { code: 'disk_full', needles: ['os error 112', 'disk full', 'no space left'] },
  { code: 'permission_denied', needles: ['os error 5', 'permission denied', 'access is denied'] },
  { code: 'path_not_found', needles: ['os error 2', 'os error 3', 'does not exist', 'not found'] },
  { code: 'zip_corrupt', needles: ['zip', 'archive'] },
  { code: 'unsupported_format', needles: ['unsupported format', 'unrecognized format', 'unknown format'] },
];

function extractRawError(err: unknown): string {
  if (err instanceof Error) {
    return err.message;
  }
  if (typeof err === 'string') {
    return err;
  }
  if (err && typeof err === 'object' && 'message' in err) {
    const msg = (err as Record<string, unknown>).message;
    if (typeof msg === 'string') return msg;
  }
  return String(err);
}

function inferErrorCode(raw: string): string | null {
  const lower = raw.toLowerCase();
  const dmMatch = lower.match(/\[dm_err:([a-z0-9_]+)\]/);
  if (dmMatch) {
    const code = dmMatch[1];
    if (KNOWN_ERROR_CODES.includes(code as typeof KNOWN_ERROR_CODES[number])) {
      return code;
    }
  }
  for (const { code, needles } of CODE_PATTERNS) {
    if (needles.some((n) => lower.includes(n))) {
      return code;
    }
  }
  return null;
}

export function formatLocalizedError(err: unknown, t: TFunc): LocalizedError {
  const raw = extractRawError(err);
  const code = inferErrorCode(raw);
  if (code) {
    return {
      message: t(`errors.${code}.message`),
      detail: t(`errors.${code}.detail`, { raw }),
      code,
    };
  }
  return {
    message: t('errors.generic.message'),
    detail: t('errors.generic.detail', { raw }),
    code: 'generic',
  };
}
