/**
 * 主进程 IPC 入参净化 + 通道策略表（无 electron 依赖）。
 * 渲染进程不可信：类型、长度、白名单在这里收口，调用方再碰 store / 文件系统。
 * 文件末尾的 IPC_CHANNEL_POLICY 是全部 IPC 通道的强制登记面（sender 角色 ACL × 入参校验器）。
 */
import { parseSimBattlePayload } from './bgSimSanitize';
import { normalizeLang } from './i18n';
import { sanitizeSettingsPatch } from './settingsSchema';

export const MAX_IPC_FILTER_STR = 100;
const MAX_IPC_ID = 128;
export const MAX_IPC_KEY = 256;
export const MAX_IPC_NAME = 500;
export const MAX_IPC_NOTE = 100_000;
const MAX_IPC_CARD_ID = 128;
/** 对局键 matchRecordKey：`${ts}:${gameType}:${myClass}:${oppClass}:${result}`，实测最长 101（M-21） */
export const MAX_IPC_MATCH_KEY = 128;
export const MAX_IPC_DECK_TEXT = 256 * 1024;
const MAX_IPC_TAGS = 100;
const MAX_IPC_TAG_LEN = 100;
export const MAX_SHARE_IMAGE_CHARS = 12 * 1024 * 1024;
export const SHARE_PNG_PREFIX = 'data:image/png;base64,';

type MatchResultFilter = 'WON' | 'LOST' | 'TIED' | '';

interface ParsedMatchFilter {
  gameType: string;
  myClass: string;
  result: MatchResultFilter;
  oppName: string;
  formatType: string;
  month: string;
  oppClass: string;
  note: string;
  coinPlay: string;
  duration: string;
}

interface ParsedMatchPageQuery extends ParsedMatchFilter {
  offset: number;
  limit: number;
  /** 游标：客户端已持有的最旧记录键（R-28）；空串 = 只按 offset */
  before: string;
}

/** 「含归档」开关（D4）：仅严格 true 才放开，`Boolean('false')===true` 不能算数 */
export function parseIncludeArchived(raw: unknown): boolean {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return false;
  return (raw as Record<string, unknown>).includeArchived === true;
}

/**
 * CSV 导出入参：`{ filter?, includeArchived? }`。filter 省略 = 全量导出（老行为），
 * 传入即与战绩页 / 分享图共用同一处 matchesFilter；includeArchived 为真时导出件含已归档历史。
 */
export function parseCsvExportOpts(raw: unknown): {
  filter?: ParsedMatchFilter;
  includeArchived: boolean;
  preserveRealNames: boolean;
} {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { includeArchived: false, preserveRealNames: false };
  }
  const r = raw as Record<string, unknown>;
  return {
    filter: r.filter === undefined ? undefined : parseMatchFilter(r.filter),
    includeArchived: r.includeArchived === true,
    preserveRealNames: r.preserveRealNames === true,
  };
}

export const MAX_IPC_PAGE_LIMIT = 1000;

function clampPageInt(raw: unknown, fallback: number, min: number, max: number): number {
  const n = Number(raw);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, Math.floor(n)));
}

function boundedString(raw: unknown, max: number): string {
  return typeof raw === 'string' ? raw.slice(0, max) : '';
}

const MONTH_KEY = /^\d{4}-\d{2}$/;

export function parseMatchFilter(raw: unknown): ParsedMatchFilter {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return {
      gameType: '',
      myClass: '',
      result: '',
      oppName: '',
      formatType: '',
      month: '',
      oppClass: '',
      note: '',
      coinPlay: '',
      duration: '',
    };
  }
  const src = raw as Record<string, unknown>;
  const result: MatchResultFilter =
    src.result === 'WON' || src.result === 'LOST' || src.result === 'TIED' ? src.result : '';
  const monthRaw = boundedString(src.month, 7);
  const coinPlay = src.coinPlay === 'coin' || src.coinPlay === 'play' ? src.coinPlay : '';
  const duration =
    src.duration === 'short' || src.duration === 'mid' || src.duration === 'long'
      ? src.duration
      : '';
  return {
    gameType: boundedString(src.gameType, MAX_IPC_FILTER_STR),
    myClass: boundedString(src.myClass, MAX_IPC_FILTER_STR),
    result,
    oppName: boundedString(src.oppName, MAX_IPC_FILTER_STR).trim(),
    formatType: boundedString(src.formatType, MAX_IPC_FILTER_STR),
    month: MONTH_KEY.test(monthRaw) ? monthRaw : '',
    oppClass: boundedString(src.oppClass, MAX_IPC_FILTER_STR),
    note: boundedString(src.note, MAX_IPC_FILTER_STR).trim(),
    coinPlay,
    duration,
  };
}

export function parseMatchPageQuery(raw: unknown): ParsedMatchPageQuery {
  const filter = parseMatchFilter(raw);
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { ...filter, offset: 0, limit: 500, before: '' };
  }
  const src = raw as Record<string, unknown>;
  return {
    ...filter,
    offset: clampPageInt(src.offset, 0, 0, Number.MAX_SAFE_INTEGER),
    limit: clampPageInt(src.limit, 500, 1, MAX_IPC_PAGE_LIMIT),
    before: parseMatchKey(src.before),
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

const CARD_SEARCH_CLASSES = new Set([
  'WARRIOR',
  'SHAMAN',
  'ROGUE',
  'PALADIN',
  'HUNTER',
  'DRUID',
  'WARLOCK',
  'MAGE',
  'PRIEST',
  'DEMONHUNTER',
  'DEATHKNIGHT',
  'NEUTRAL',
]);
const CARD_SEARCH_RARITIES = new Set(['COMMON', 'RARE', 'EPIC', 'LEGENDARY']);
const CARD_SEARCH_TYPES = new Set(['MINION', 'SPELL', 'WEAPON', 'LOCATION']);
const CARD_SEARCH_COST = /^(?:[0-6]|7\+)$/;

interface ParsedCardSearch {
  query: string;
  cardClass: string;
  rarity: string;
  type: string;
  cost: string;
  format: number;
}

export function parseHeroClass(raw: unknown): string {
  const src =
    raw && typeof raw === 'object' && !Array.isArray(raw)
      ? ((raw as { cardClass?: unknown; klass?: unknown }).cardClass ??
        (raw as { klass?: unknown }).klass)
      : raw;
  const klass = boundedString(src, MAX_IPC_FILTER_STR).toUpperCase();
  if (!klass || klass === 'NEUTRAL' || !CARD_SEARCH_CLASSES.has(klass)) return '';
  return klass;
}

export function parseDeckStatsQuery(raw: unknown): { deckCode: string; deckName: string } {
  if (typeof raw === 'string') {
    return { deckCode: boundedString(raw, MAX_IPC_DECK_TEXT).trim(), deckName: '' };
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return { deckCode: '', deckName: '' };
  const q = raw as { deckCode?: unknown; deckName?: unknown };
  return {
    deckCode: boundedString(q.deckCode, MAX_IPC_DECK_TEXT).trim(),
    // 卡组名与 deck-lib-save 同上限
    deckName: boundedString(q.deckName, MAX_IPC_NAME).trim(),
  };
}

export function parseCardSearch(raw: unknown): ParsedCardSearch {
  const empty: ParsedCardSearch = {
    query: '',
    cardClass: '',
    rarity: '',
    type: '',
    cost: '',
    format: 0,
  };
  if (typeof raw === 'string') return { ...empty, query: boundedString(raw, 80).trim() };
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return empty;
  const src = raw as Record<string, unknown>;
  const cardClass = boundedString(src.cardClass, MAX_IPC_FILTER_STR).toUpperCase();
  const rarity = boundedString(src.rarity, 20).toUpperCase();
  const type = boundedString(src.type, 20).toUpperCase();
  const costRaw = boundedString(src.cost, 8);
  const format = Number(src.format);
  return {
    query: boundedString(src.query, 80).trim(),
    cardClass: CARD_SEARCH_CLASSES.has(cardClass) ? cardClass : '',
    rarity: CARD_SEARCH_RARITIES.has(rarity) ? rarity : '',
    type: CARD_SEARCH_TYPES.has(type) ? type : '',
    cost: CARD_SEARCH_COST.test(costRaw) ? costRaw : '',
    format: format === 1 || format === 2 ? format : 0,
  };
}

export function parseEncodeDeck(raw: unknown): {
  format: number;
  heroes: number[];
  cards: [number, number][];
  sideboards: { card: number; owner: number; count: number }[];
} | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const format = Number(src.format);
  if (!Number.isFinite(format) || format <= 0) return null;
  if (!Array.isArray(src.heroes) || !src.heroes.length || src.heroes.length > 4) return null;
  const heroes: number[] = [];
  for (const h of src.heroes) {
    const n = Number(h);
    if (!Number.isInteger(n) || n <= 0) return null;
    heroes.push(n);
  }
  if (!Array.isArray(src.cards) || src.cards.length > 120) return null;
  const cards: [number, number][] = [];
  for (const row of src.cards) {
    if (!Array.isArray(row) || row.length < 2) return null;
    const id = Number(row[0]);
    const count = Number(row[1]);
    if (!Number.isInteger(id) || id <= 0 || !Number.isInteger(count) || count <= 0 || count > 40) {
      return null;
    }
    cards.push([id, count]);
  }
  const sideboards: { card: number; owner: number; count: number }[] = [];
  if (src.sideboards !== undefined) {
    if (!Array.isArray(src.sideboards) || src.sideboards.length > 120) return null;
    for (const row of src.sideboards) {
      if (!row || typeof row !== 'object' || Array.isArray(row)) return null;
      const rec = row as Record<string, unknown>;
      const card = Number(rec.card);
      const owner = Number(rec.owner);
      const count = Number(rec.count);
      if (
        !Number.isInteger(card) ||
        card <= 0 ||
        !Number.isInteger(owner) ||
        owner <= 0 ||
        !Number.isInteger(count) ||
        count <= 0
      ) {
        return null;
      }
      sideboards.push({ card, owner, count });
    }
  }
  return { format, heroes, cards, sideboards };
}

/** 对局键（set-match-note / import-opp-from-match / export-match-replay 共用一套上限与净化） */
export function parseMatchKey(raw: unknown): string {
  return boundedString(raw, MAX_IPC_MATCH_KEY).trim();
}

/** 回放导出入参：保留旧标量 key 兼容；新 UI 传 `{ key, preserveRealNames }`。 */
export function parseReplayExportOpts(raw: unknown): {
  key: string;
  preserveRealNames: boolean;
} {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { key: parseMatchKey(raw), preserveRealNames: false };
  }
  const opts = raw as Record<string, unknown>;
  return {
    key: parseMatchKey(opts.key),
    preserveRealNames: opts.preserveRealNames === true,
  };
}

export function parseMatchNotePayload(raw: unknown): { key: string; note: string } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const src = raw as Record<string, unknown>;
  const key = parseMatchKey(src.key);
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
  const patch: { name?: string; tags?: string[]; notes?: string; code?: string; klass?: string } =
    {};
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

const MAX_SHARE_IMAGE_SIDE = 8192;
const MAX_SHARE_IMAGE_PIXELS = 32_000_000;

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

export function saveDialogFilePath(res: {
  canceled?: boolean;
  filePath?: string;
}): string | undefined {
  if (res.canceled || !res.filePath) return undefined;
  return res.filePath;
}

export function openDialogDir(res: {
  canceled?: boolean;
  filePaths?: readonly string[];
}): string | undefined {
  if (res.canceled || !res.filePaths?.[0]) return undefined;
  return res.filePaths[0];
}

/**
 * errno → 面向渲染层的稳定错误码（M10）。
 * 原实现把 `Error.message` 原样回渲染层——里面常含 userData 绝对路径、临时文件名，
 * 主播模式下这些会直接出现在直播画面的 toast 里。真实 message 仍会进日志文件取证。
 */
const IPC_ERRNO_CODES: Record<string, string> = {
  ENOENT: 'notfound',
  EACCES: 'denied',
  EPERM: 'denied',
  EROFS: 'denied',
  ENOSPC: 'nospace',
  EDQUOT: 'nospace',
  EBUSY: 'busy',
  EMFILE: 'busy',
  ENFILE: 'busy',
  EISDIR: 'write',
  ENOTDIR: 'write',
  EEXIST: 'write',
};

/**
 * 主进程自定义的语义标识（如 deck-library-load-failed）本身就是码，不含路径，原样回传；
 * 判据是「kebab-case 单词」——真实的 I/O message 带空格 / 冒号 / 路径分隔符，一律不匹配。
 */
const IPC_ERROR_CODE_RE = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/;

export function ipcErrorCode(err: unknown, fallback = 'error'): string {
  if (!(err instanceof Error)) return fallback;
  const errno = (err as NodeJS.ErrnoException).code;
  if (typeof errno === 'string' && IPC_ERRNO_CODES[errno]) return IPC_ERRNO_CODES[errno];
  const message = err.message.trim();
  if (message.length <= 64 && IPC_ERROR_CODE_RE.test(message)) return message;
  return fallback;
}

/**
 * 捕获到的异常 → 回渲染层的错误码。**绝不回传原始 message**（M10）：
 * 取证靠日志文件（console.warn 已接到滚动 appender 上）。
 */
export function ipcCaughtError(err: unknown, fallback = 'error'): string {
  return ipcErrorCode(err, fallback);
}

export function ipcOk(): { ok: true; error: null } {
  return { ok: true, error: null };
}

/** 设置已落盘，但部分副作用未生效（A05）。空列表与 ipcOk() 同形，避免调用方误判失败。 */
export function ipcOkApplied(failed: readonly string[] = []): {
  ok: true;
  error: null;
  applyErrors?: string[];
} {
  return failed.length ? { ok: true, error: null, applyErrors: [...failed] } : ipcOk();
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

export function ipcOkOrNotFound(
  updated: unknown,
): { ok: true; error: null } | { ok: false; error: string } {
  return updated ? ipcOk() : ipcErr('notfound');
}

export function ipcOpenDirResult(
  found: boolean,
  error?: string,
): { ok: true } | { ok: false; error?: string } {
  if (found) return { ok: true };
  return error ? { ok: false, error } : { ok: false };
}

/* ---- 皮肤 / 引导 / 悬浮层深链的入参（FINAL-SPEC v1.1 §6.1 / §7.4） ---- */

/** 主窗可跳转的页签（与 index.html 的 section#tab-* 同集合） */
const MAIN_TABS = ['status', 'deck', 'decklib', 'matches', 'arena', 'settings'] as const;
type MainTab = (typeof MAIN_TABS)[number];

interface FocusMainTarget {
  tab: MainTab;
  /** 可选的高亮锚点 id（`#set-opacity` 这类）；只接受 id 字符集，不接受选择器 */
  anchor?: string;
}

/** 悬浮层「更多设置…」深链：`focusMain('settings', 'set-opacity')`（§6.1 工具 1） */
export function parseFocusMainTarget(raw: unknown): FocusMainTarget | null {
  const o = raw as { tab?: unknown; anchor?: unknown } | null;
  const tab = o?.tab;
  if (typeof tab !== 'string' || !(MAIN_TABS as readonly string[]).includes(tab)) return null;
  const anchor =
    typeof o?.anchor === 'string' && /^[A-Za-z][\w-]{0,63}$/.test(o.anchor) ? o.anchor : undefined;
  return { tab: tab as MainTab, anchor };
}

/** 悬浮层给主窗的次要提示（§6.1 工具 3 的锁定穿透 toast）：只传状态与 i18n 键，不传自由文本 */
const OVERLAY_NOTICE_KINDS = ['ok', 'warn', 'err', 'info'] as const;
type OverlayNoticeKind = (typeof OVERLAY_NOTICE_KINDS)[number];

interface OverlayNotice {
  kind: OverlayNoticeKind;
  key: string;
}

export function parseOverlayNotice(raw: unknown): OverlayNotice | null {
  const o = raw as { kind?: unknown; key?: unknown } | null;
  const kind = o?.kind;
  const key = o?.key;
  if (typeof kind !== 'string' || !(OVERLAY_NOTICE_KINDS as readonly string[]).includes(kind))
    return null;
  // 只接受 i18n 键形态，杜绝把任意串渲染进主窗 toast
  if (typeof key !== 'string' || !/^[a-z][\w.]{0,63}$/i.test(key)) return null;
  return { kind: kind as OverlayNoticeKind, key };
}

/** 皮肤导出：名字 + 已校验过的 JSON 文本（体积上限与 shared/skin.ts 同值 64KB） */
interface SkinExportPayload {
  name: string;
  json: string;
}

export function parseSkinExportPayload(raw: unknown): SkinExportPayload | null {
  const o = raw as { name?: unknown; json?: unknown } | null;
  const name = typeof o?.name === 'string' ? o.name.slice(0, 48) : '';
  const json = o?.json;
  if (typeof json !== 'string' || !json || json.length > 64 * 1024) return null;
  try {
    const parsed: unknown = JSON.parse(json);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
  } catch {
    return null;
  }
  return { name, json };
}

const USER_SKIN_ID_RE = /^[a-z0-9][a-z0-9-]{0,47}$/;

export function parseUserSkinId(raw: unknown): string | null {
  return typeof raw === 'string' && USER_SKIN_ID_RE.test(raw) ? raw : null;
}

export function parseUserSkinSavePayload(
  raw: unknown,
): { id?: string; name: string; json: string; image: string } | null {
  const o = raw as { id?: unknown; name?: unknown; json?: unknown; image?: unknown } | null;
  if (!o || typeof o.name !== 'string') return null;
  const name = o.name
    .replace(/[\u0000-\u001f]/g, '')
    .trim()
    .slice(0, 64);
  if (!name) return null;
  const parsed = parseSkinExportPayload({ name, json: o.json });
  if (!parsed) return null;
  const id = o.id === undefined ? undefined : parseUserSkinId(o.id);
  if (o.id !== undefined && !id) return null;
  const image = typeof o.image === 'string' ? o.image.slice(0, 4096) : '';
  return { ...(id ? { id } : {}), name, json: parsed.json, image };
}

export function parseUserSkinRenamePayload(raw: unknown): { id: string; name: string } | null {
  const o = raw as { id?: unknown; name?: unknown } | null;
  const id = parseUserSkinId(o?.id);
  const name =
    typeof o?.name === 'string'
      ? o.name
          .replace(/[\u0000-\u001f]/g, '')
          .trim()
          .slice(0, 64)
      : '';
  return id && name ? { id, name } : null;
}

/* ---- get-card-details 的外联限流（M10） ---- */

/**
 * 卡面详情对所有窗口角色开放，且品质卡会触发官网插画外联。悬浮层 hover 一路划过去
 * 就能打出几十次请求，被注入的渲染层更可以拿它当代理刷上游。
 * 这里只限**外联**那一段：本地卡牌数据照常返回，超额时不发网络请求（UI 退化成无插画）。
 */
export const CARD_DETAILS_FETCH_WINDOW_MS = 10_000;
export const CARD_DETAILS_FETCH_MAX = 20;

export class RateLimiter {
  private hits: number[] = [];

  constructor(
    private readonly windowMs: number,
    private readonly max: number,
  ) {}

  /** 允许则记一次并返回 true；超额返回 false（不记，避免把窗口一直顶满） */
  allow(now: number): boolean {
    const from = now - this.windowMs;
    if (this.hits.length && this.hits[0] < from) {
      this.hits = this.hits.filter((t) => t >= from);
    }
    if (this.hits.length >= this.max) return false;
    this.hits.push(now);
    return true;
  }

  get pending(): number {
    return this.hits.length;
  }
}

/* ------------------------------------------------------------------------------------------------
 * IPC 通道注册表：sender 角色 ACL × 入参校验器（P1-7 / P1-11，一张表解决）
 * ---------------------------------------------------------------------------------------------- */

/** 窗口角色：main=主窗口（全量 API）；overlay=全屏悬浮层；extra=独立面板（双屏，复用悬浮层 preload） */
export type IpcRole = 'main' | 'overlay' | 'extra';

/** 入参校验器登记：按位置对应 handler 各入参，登记的必须是 handler 内实际调用的同一函数；无入参通道显式 'none' */
type IpcValidators = 'none' | readonly ((raw: unknown) => unknown)[];

/**
 * 按策略表顺序把 validators 应用到 handler 入参（event 之后的位置参数）。
 * validators === 'none' 时原样浅拷贝，不改元素引用。
 * 登记数量多于实参时对缺省位置传入 undefined（与 handler 漏传一致）。
 */
export function applyIpcValidators(validators: IpcValidators, args: readonly unknown[]): unknown[] {
  if (validators === 'none') return args.slice();
  const out = args.slice();
  for (let i = 0; i < validators.length; i++) {
    out[i] = validators[i](args[i]);
  }
  return out;
}

interface IpcChannelPolicy {
  kind: 'handle' | 'on';
  /** 允许调用的窗口角色白名单；sender 未登记角色（未知 webContents）一律拒绝 */
  roles: readonly IpcRole[];
  validators: IpcValidators;
}

const ALL_WINDOWS = ['main', 'overlay', 'extra'] as const;
const MAIN_ONLY = ['main'] as const;
/** 悬浮层与独立面板共用 preload-overlay.ts，最小暴露面一致 */
const OVERLAY_WINDOWS = ['overlay', 'extra'] as const;

/**
 * 通道策略表：channel → { 注册方式, 允许角色, 入参校验器 }。
 * - 新增通道必须先在此登记：main.ts 的 handleIpc/onIpc 只接受本表键（编译期 keyof 约束），
 *   测试再扫描 main.ts / preload* 源码锁定集合一致，防"注册了通道却漏登记/漏校验"。
 * - overlay/extra 的授权面与 preload-overlay.ts 暴露的成员一一对应（onState 是推送订阅、
 *   不走 invoke），其余通道仅主窗口可调（文件对话框、CSV 导出、备份、清除战绩、
 *   卡组库写操作、httpOverlay token 等特权面不下发悬浮层）。
 *   2026-09-19 为「悬浮层内切换卡组」新增两条：deck-lib-list（只读列表）与
 *   import-deck（换上某副卡组，入参仍过 parseDeckText）。
 * - set-setting 虽对悬浮层开放，但 main 侧还会按角色过滤键（settingsSchema.ts
 *   restrictSettingsPatchToOverlayKeys：仅 overlayPos* 与 overlaySize*），与 preload 过滤构成纵深。
 */
export const IPC_CHANNEL_POLICY = {
  'get-state': { kind: 'handle', roles: ALL_WINDOWS, validators: 'none' },
  /** 渲染层就绪信号：仅 --smoke 消费（判定页面能跑起来）；常规运行下无副作用 */
  'renderer-ready': { kind: 'on', roles: ALL_WINDOWS, validators: 'none' },
  'set-lang': { kind: 'handle', roles: MAIN_ONLY, validators: [normalizeLang] },
  'set-setting': { kind: 'handle', roles: ALL_WINDOWS, validators: [sanitizeSettingsPatch] },
  /**
   * 跨包（WP-G 悬浮层内切换卡组）：对悬浮层开放。入参仍过 parseDeckText，
   * 主进程侧照旧只认合法卡组码 / 卡组文本，开放的只是「谁能发」。
   */
  'import-deck': { kind: 'handle', roles: ALL_WINDOWS, validators: [parseDeckText] },
  'clear-deck': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'import-opp-deck': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckText] },
  'clear-opp-deck': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'refresh-cards': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'get-match-page': { kind: 'handle', roles: MAIN_ONLY, validators: [parseMatchPageQuery] },
  'get-match-summary': { kind: 'handle', roles: MAIN_ONLY, validators: [parseMatchFilter] },
  'get-archive-summary': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'get-arena-runs': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'set-arena-mode': { kind: 'handle', roles: MAIN_ONLY, validators: [parseArenaModePayload] },
  'set-match-note': { kind: 'handle', roles: MAIN_ONLY, validators: [parseMatchNotePayload] },
  /** 跨包（WP-G）：悬浮层要列出卡组库才能「切到下一套」；只读，无副作用 */
  'deck-lib-list': { kind: 'handle', roles: ALL_WINDOWS, validators: 'none' },
  'analyze-deck': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckText] },
  'deck-lib-save': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckLibSave] },
  'deck-lib-update': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckLibUpdate] },
  'deck-lib-delete': { kind: 'handle', roles: MAIN_ONLY, validators: [parseCardId] },
  'deck-lib-save-current': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'overlay-set-ignore': { kind: 'handle', roles: ALL_WINDOWS, validators: [parseOverlayIgnore] },
  'open-logs-dir': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'open-backups-dir': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  /**
   * 引导第 2 步「我已重启」：重跑一次 log.config 自检。炉石退出时会重写这个文件，
   * 所以「改过 → 提示重启」的结论在玩家真重启后必须重算，不能只靠启动那一次。
   */
  'recheck-log-config': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'get-card-details': {
    kind: 'handle',
    roles: ALL_WINDOWS,
    validators: [parseCardId, parsePremium],
  },
  'toggle-secret': { kind: 'handle', roles: OVERLAY_WINDOWS, validators: [parseCardId] },
  'get-http-overlay-url': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'rotate-http-overlay-token': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'simulate-bg-battle': {
    kind: 'handle',
    roles: OVERLAY_WINDOWS,
    validators: [parseSimBattlePayload],
  },
  /** 导出 CSV；主播模式默认脱敏，只有 preserveRealNames === true 才保留真实名。 */
  'export-matches-csv': { kind: 'handle', roles: MAIN_ONLY, validators: [parseCsvExportOpts] },
  'backup-data': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  /** 诊断包导出（M1）：日志 + 脱敏设置 + 环境说明，用户选目录后落一个文件夹 */
  'export-diagnostics': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  /** 数据恢复入口（M8）：从备份目录回填 userData，随后要求重启 */
  'restore-data': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  /** 手动清除全部战绩：主进程二次确认 + 先备份后清空（M-01 / Q1a） */
  'clear-matches': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'save-share-image': { kind: 'handle', roles: MAIN_ONLY, validators: [parseShareImageDataUrl] },
  'encode-deck': { kind: 'handle', roles: MAIN_ONLY, validators: [parseEncodeDeck] },
  /** 组卡器载入已有卡组码：解码成 { format, heroes, cards } 交给草稿 */
  'decode-deck': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckText] },
  'import-opp-from-match': { kind: 'handle', roles: MAIN_ONLY, validators: [parseMatchKey] },
  'export-match-replay': { kind: 'handle', roles: MAIN_ONLY, validators: [parseReplayExportOpts] },
  'search-cards': { kind: 'handle', roles: MAIN_ONLY, validators: [parseCardSearch] },
  'hero-dbf-for-class': { kind: 'handle', roles: MAIN_ONLY, validators: [parseHeroClass] },
  'get-deck-stats': { kind: 'handle', roles: MAIN_ONLY, validators: [parseDeckStatsQuery] },
  /* ---- 皮肤文件面（§7.1-3 / §7.4）：对话框与磁盘写入是特权面，只对主窗开放 ---- */
  'skin-pick-image': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'skin-remove-image': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'skin-export': { kind: 'handle', roles: MAIN_ONLY, validators: [parseSkinExportPayload] },
  'skin-import': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'skin-preset-list': { kind: 'handle', roles: MAIN_ONLY, validators: 'none' },
  'skin-preset-save': { kind: 'handle', roles: MAIN_ONLY, validators: [parseUserSkinSavePayload] },
  'skin-preset-rename': {
    kind: 'handle',
    roles: MAIN_ONLY,
    validators: [parseUserSkinRenamePayload],
  },
  'skin-preset-delete': { kind: 'handle', roles: MAIN_ONLY, validators: [parseUserSkinId] },
  'skin-preset-select': { kind: 'handle', roles: MAIN_ONLY, validators: [parseUserSkinId] },
  /* ---- 悬浮层就地工具条的三条退化 / 反馈通道（§6.1 / §6.13） ---- */
  'focus-main': { kind: 'handle', roles: OVERLAY_WINDOWS, validators: [parseFocusMainTarget] },
  /**
   * 教练提示已展示一次。悬浮层**不直写** `overlayHintsSeen`（它不在写入白名单里），
   * 只发这条无参 IPC，由主进程自增并落盘，上限 9（§7.5）。
   */
  'overlay-hint-shown': { kind: 'handle', roles: OVERLAY_WINDOWS, validators: 'none' },
  'overlay-notify': { kind: 'handle', roles: OVERLAY_WINDOWS, validators: [parseOverlayNotice] },
} as const satisfies Record<string, IpcChannelPolicy>;

type IpcChannelName = keyof typeof IPC_CHANNEL_POLICY;
/** ipcMain.handle 类通道（编译期约束 handleIpc 只能包 handle 通道，onIpc 同理） */
export type IpcHandleChannel = {
  [K in IpcChannelName]: (typeof IPC_CHANNEL_POLICY)[K]['kind'] extends 'handle' ? K : never;
}[IpcChannelName];
export type IpcOnChannel = Exclude<IpcChannelName, IpcHandleChannel>;

export function applyIpcChannelArgs(channel: IpcChannelName, args: readonly unknown[]): unknown[] {
  return applyIpcValidators(IPC_CHANNEL_POLICY[channel].validators, args);
}

/** sender ACL 判定：未登记角色（未知/已销毁窗口）一律 false——fail-close */
export function ipcSenderAllowed(
  role: IpcRole | undefined,
  allowed: readonly IpcRole[],
): role is IpcRole {
  return role !== undefined && allowed.includes(role);
}

export function ipcSenderIsMain(role: IpcRole | undefined): boolean {
  return role === 'main';
}

/** 未授权 sender 的统一错误（handle 通道返回值；on 通道无返回值直接丢弃） */
export function ipcForbidden(): { ok: false; error: string } {
  return ipcErr('forbidden');
}
