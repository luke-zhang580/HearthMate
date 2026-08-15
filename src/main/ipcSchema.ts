/**
 * 主进程 IPC 入参净化（无 electron 依赖）。
 * 渲染进程不可信：类型、长度、白名单在这里收口，调用方再碰 store / 文件系统。
 */

export const MAX_IPC_FILTER_STR = 100;
export const MAX_IPC_ID = 128;
export const MAX_IPC_KEY = 256;
export const MAX_IPC_NAME = 500;
export const MAX_IPC_NOTE = 100_000;
export const MAX_IPC_CARD_ID = 128;
export const MAX_IPC_DECK_TEXT = 256 * 1024;
export const MAX_IPC_TAGS = 100;
export const MAX_IPC_TAG_LEN = 100;
export const MAX_SHARE_IMAGE_CHARS = 12 * 1024 * 1024;
export const SHARE_PNG_PREFIX = 'data:image/png;base64,';

export type MatchResultFilter = 'WON' | 'LOST' | 'TIED' | '';

export interface ParsedMatchFilter {
  gameType: string;
  myClass: string;
  result: MatchResultFilter;
}

export interface ParsedMatchPageQuery extends ParsedMatchFilter {
  offset: number;
  limit: number;
}

export const MAX_IPC_PAGE_LIMIT = 1000;

function clampPageInt(raw: unknown, fallback: number, min: number, max: number): number {
  const n = Number(raw);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, Math.floor(n)));
}

export function boundedString(raw: unknown, max: number): string {
  return typeof raw === 'string' ? raw.slice(0, max) : '';
}

export function parseMatchFilter(raw: unknown): ParsedMatchFilter {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { gameType: '', myClass: '', result: '' };
  }
  const src = raw as Record<string, unknown>;
  const result: MatchResultFilter =
    src.result === 'WON' || src.result === 'LOST' || src.result === 'TIED' ? src.result : '';
  return {
    gameType: boundedString(src.gameType, MAX_IPC_FILTER_STR),
    myClass: boundedString(src.myClass, MAX_IPC_FILTER_STR),
    result,
  };
}

export function parseMatchPageQuery(raw: unknown): ParsedMatchPageQuery {
  const filter = parseMatchFilter(raw);
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { ...filter, offset: 0, limit: 500 };
  }
  const src = raw as Record<string, unknown>;
  return {
    ...filter,
    offset: clampPageInt(src.offset, 0, 0, Number.MAX_SAFE_INTEGER),
    limit: clampPageInt(src.limit, 500, 1, MAX_IPC_PAGE_LIMIT),
  };
}

export function parseArenaModePayload(
  raw: unknown,
): { runId: string; mode: 'normal' | 'underground' } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const runId = boundedString(src.runId, MAX_IPC_ID);
  const mode = src.mode === 'normal' || src.mode === 'underground' ? src.mode : undefined;
  if (!runId || !mode) return null;
  return { runId, mode };
}

export function parseMatchNotePayload(raw: unknown): { key: string; note: string } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const key = boundedString(src.key, MAX_IPC_KEY);
  if (!key) return null;
  return { key, note: boundedString(src.note, MAX_IPC_NOTE) };
}

export function parseCardId(raw: unknown): string {
  return boundedString(raw, MAX_IPC_CARD_ID).trim();
}

/** 品质：1 金 / 2 钻 / 3 异画；其余视为普通 */
export function parsePremium(raw: unknown): number | undefined {
  return raw === 1 || raw === 2 || raw === 3 ? raw : undefined;
}

export function parseDeckText(raw: unknown): string {
  return boundedString(raw, MAX_IPC_DECK_TEXT);
}

function parseTags(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((tag): tag is string => typeof tag === 'string')
    .slice(0, MAX_IPC_TAGS)
    .map((tag) => tag.slice(0, MAX_IPC_TAG_LEN));
}

export function parseDeckLibSave(
  raw: unknown,
): { name: string; code: string; tags: string[]; notes: string } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const code = boundedString(src.code, MAX_IPC_DECK_TEXT);
  if (!code) return null;
  return {
    name: boundedString(src.name, MAX_IPC_NAME).trim(),
    code,
    tags: parseTags(src.tags),
    notes: boundedString(src.notes, MAX_IPC_NOTE),
  };
}

export function parseDeckLibUpdate(raw: unknown): {
  id: string;
  patch: { name?: string; tags?: string[]; notes?: string; code?: string; klass?: string };
} | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const id = boundedString(src.id, MAX_IPC_ID);
  if (!id) return null;
  const patchRaw =
    src.patch && typeof src.patch === 'object' && !Array.isArray(src.patch)
      ? (src.patch as Record<string, unknown>)
      : {};
  const patch: { name?: string; tags?: string[]; notes?: string; code?: string; klass?: string } = {};
  if (typeof patchRaw.name === 'string') patch.name = patchRaw.name.slice(0, MAX_IPC_NAME);
  if (typeof patchRaw.notes === 'string') patch.notes = patchRaw.notes.slice(0, MAX_IPC_NOTE);
  if (typeof patchRaw.code === 'string') patch.code = patchRaw.code.slice(0, MAX_IPC_DECK_TEXT);
  if (typeof patchRaw.klass === 'string') patch.klass = patchRaw.klass.slice(0, MAX_IPC_FILTER_STR);
  if (Array.isArray(patchRaw.tags)) patch.tags = parseTags(patchRaw.tags);
  return { id, patch };
}

export function parseShareImageDataUrl(raw: unknown): string | null {
  const dataURL = boundedString(raw, MAX_SHARE_IMAGE_CHARS + 1);
  if (!dataURL.startsWith(SHARE_PNG_PREFIX) || dataURL.length > MAX_SHARE_IMAGE_CHARS) return null;
  return dataURL;
}

export const MAX_SHARE_IMAGE_SIDE = 8192;
export const MAX_SHARE_IMAGE_PIXELS = 32_000_000;

export function shareImageSizeOk(width: number, height: number): boolean {
  if (!Number.isFinite(width) || !Number.isFinite(height)) return false;
  if (width <= 0 || height <= 0) return false;
  if (width > MAX_SHARE_IMAGE_SIDE || height > MAX_SHARE_IMAGE_SIDE) return false;
  return width * height <= MAX_SHARE_IMAGE_PIXELS;
}

export function shareImageRejectReason(opts: {
  parsed: string | null | undefined;
  empty: boolean;
  width: number;
  height: number;
}): 'baddata' | undefined {
  if (!opts.parsed || opts.empty || !shareImageSizeOk(opts.width, opts.height)) return 'baddata';
  return undefined;
}

/** ISO 日期前 10 位；非法则无日期后缀 */
export function sharePngDefaultName(iso: string): string {
  const day = iso.slice(0, 10);
  return /^\d{4}-\d{2}-\d{2}$/.test(day) ? `hearthmate-share-${day}.png` : 'hearthmate-share.png';
}

export function sharePngSaveDialogOpts(iso: string): {
  defaultPath: string;
  filters: { name: string; extensions: string[] }[];
} {
  return {
    defaultPath: sharePngDefaultName(iso),
    filters: [{ name: 'PNG', extensions: ['png'] }],
  };
}

/** overlay 忽略鼠标：仅严格 true 才开启。Boolean("false")===true 会误开。 */
export function parseOverlayIgnore(raw: unknown): boolean {
  return raw === true;
}

export const MATCHES_CSV_DEFAULT_NAME = 'hearthmate-matches.csv';

export function matchesCsvSaveDialogOpts(): {
  defaultPath: string;
  filters: { name: string; extensions: string[] }[];
} {
  return {
    defaultPath: MATCHES_CSV_DEFAULT_NAME,
    filters: [{ name: 'CSV', extensions: ['csv'] }],
  };
}

export function ipcBadCode(): { ok: false; error: string } {
  return ipcErr('badcode');
}

export function ipcPayloadParsed<T>(parsed: T | null | undefined | false): parsed is T {
  return !!parsed;
}

export function ipcNonEmpty(value: string | null | undefined): value is string {
  return !!value;
}

export function ipcHasDeckCode<T extends { code?: string }>(
  deck: T | null | undefined,
): deck is T & { code: string } {
  return !!deck?.code;
}

export function ipcNoDeck(): { ok: false; error: string } {
  return ipcErr('nodeck');
}

export function ipcInvalid(): { ok: false; error: string } {
  return ipcErr('invalid');
}

export function ipcNotFound(): { ok: false; error: string } {
  return ipcErr('notfound');
}

export function ipcUnavailable(): { ok: false; error: string } {
  return ipcErr('unavailable');
}

export function ipcWrite(): { ok: false; error: string } {
  return ipcErr('write');
}

export function saveDialogFilePath(res: { canceled?: boolean; filePath?: string }): string | undefined {
  if (res.canceled || !res.filePath) return undefined;
  return res.filePath;
}

export function openDialogDir(res: { canceled?: boolean; filePaths?: readonly string[] }): string | undefined {
  if (res.canceled || !res.filePaths?.[0]) return undefined;
  return res.filePaths[0];
}

export function ipcCaughtError(err: unknown, fallback = 'error'): string {
  return err instanceof Error ? err.message : fallback;
}

export function ipcOk(): { ok: true; error: null } {
  return { ok: true, error: null };
}

export function ipcErr(error: string): { ok: false; error: string } {
  return { ok: false, error };
}

/** 导入类 IPC：有错误串则失败，否则成功（error 字段原样回传） */
export function ipcImportResult(error: string | undefined | null): {
  ok: boolean;
  error: string | undefined | null;
} {
  return { ok: !error, error };
}

export function ipcCanceled(): { ok: false; error: 'cancel' } {
  return { ok: false, error: 'cancel' };
}

export function ipcSavedPath(filePath: string): { ok: true; path: string } {
  return { ok: true, path: filePath };
}

export function ipcBadData(): { ok: false; error: 'baddata' } {
  return { ok: false, error: 'baddata' };
}

export function ipcOkFlag(ok: boolean): { ok: boolean; error: null } {
  return { ok, error: null };
}

export function ipcOkOrNotFound(updated: unknown): { ok: true; error: null } | { ok: false; error: string } {
  return updated ? ipcOk() : ipcErr('notfound');
}

export function ipcOpenDirResult(found: boolean): { ok: true } | { ok: false } {
  return found ? { ok: true } : { ok: false };
}
