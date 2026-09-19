import {
  cleanupStaleTempFiles,
  isNotFoundError,
  readJsonArraySafe,
  writeFileAtomic,
  writeJsonAtomic,
  type JsonCorruptInfo,
} from './fsSafe';
import type { MatchRecord, MatchSummary, MatchSummaryBucket, StoreIssue } from './types';
import {
  MATCH_ACTIVE_RECORDS_MAX,
  MATCH_PAGE_DEFAULT_LIMIT,
  MATCH_PAGE_MAX_LIMIT,
} from '../shared/matches.js';

export type { MatchSummary, MatchSummaryBucket };
import {
  matchMonthKey,
  matchOppNameHits,
  matchNoteHits,
  matchDurationBucket,
  matchRateFromWl,
} from './matchRecord';
import { parseBgBoardExport } from './bgBoardIo';
import { deckListFingerprint } from './deckstring';
import { isBattlegroundsType } from './hs/powerLog';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { createHash } from 'node:crypto';

/**
 * 活动集上限（D-01）。语义是滚动而非截断：超出即把最旧记录**先追加进归档文件**
 * （append-only 的 matches.archive.jsonl），成功后才从活动集移除；归档失败则本轮不裁剪。
 */
export const MAX_RECORDS = MATCH_ACTIVE_RECORDS_MAX;
const MAX_WAL_OPS = 100;
/** matches.json → matches.archive.jsonl */
export function matchArchivePath(file: string): string {
  return `${file.replace(/\.json$/i, '')}.archive.jsonl`;
}
/** matches.archive.jsonl → matches.archive.index.json（按月聚合缓存，D4） */
export function matchArchiveIndexPath(archiveFile: string): string {
  return `${archiveFile.replace(/\.jsonl$/i, '')}.index.json`;
}

/** 归档索引格式版本；口径变化时 +1，旧索引直接重建 */
export const MATCH_ARCHIVE_INDEX_VERSION = 1;

/**
 * 归档按月聚合索引（D4）。归档文件是 append-only 的，因此**字节数即指纹**：
 * size 不变就复用索引，不必为了一个「共几局」把整份 JSONL 重读一遍；
 * clearAll 会把归档截成 0 字节，size 同样变化，不存在「清空后还报旧数字」。
 */
export interface MatchArchiveIndex {
  v: number;
  size: number;
  total: number;
  months: Record<string, MatchSummaryBucket>;
}

export function emptyArchiveIndex(): MatchArchiveIndex {
  return { v: MATCH_ARCHIVE_INDEX_VERSION, size: 0, total: 0, months: {} };
}

/** 索引反序列化：版本/字段不符一律当缺失（重建成本只是一次顺序读） */
export function decodeArchiveIndex(text: string): MatchArchiveIndex | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
  const o = parsed as Record<string, unknown>;
  if (o.v !== MATCH_ARCHIVE_INDEX_VERSION) return undefined;
  if (typeof o.size !== 'number' || !Number.isFinite(o.size) || o.size < 0) return undefined;
  if (typeof o.total !== 'number' || !Number.isFinite(o.total) || o.total < 0) return undefined;
  if (!o.months || typeof o.months !== 'object' || Array.isArray(o.months)) return undefined;
  const months: Record<string, MatchSummaryBucket> = {};
  for (const [key, value] of Object.entries(o.months as Record<string, unknown>)) {
    if (!/^\d{4}-\d{2}$/.test(key)) return undefined;
    if (!value || typeof value !== 'object' || Array.isArray(value)) return undefined;
    const b = value as Record<string, unknown>;
    for (const field of ['w', 'l', 'tied', 'total'] as const) {
      if (typeof b[field] !== 'number' || !Number.isFinite(b[field])) return undefined;
    }
    months[key] = {
      w: b.w as number,
      l: b.l as number,
      tied: b.tied as number,
      total: b.total as number,
    };
  }
  return { v: MATCH_ARCHIVE_INDEX_VERSION, size: o.size, total: o.total, months };
}

/** 由归档记录算按月聚合（纯函数：索引重建与测试共用） */
export function archiveIndexFrom(records: readonly MatchRecord[], size: number): MatchArchiveIndex {
  const months: Record<string, MatchSummaryBucket> = {};
  for (const rec of records) {
    const key = matchMonthKey(rec.ts);
    addSummaryResult((months[key] ??= summaryBucket()), rec.result);
  }
  return { v: MATCH_ARCHIVE_INDEX_VERSION, size, total: records.length, months };
}

/**
 * 归档的清除前备份（P2-19）：matches.archive.jsonl → matches.archive.pre-clear-<ts>.jsonl。
 * 与 matchesClear 的 matches.pre-clear-<ts>.json 同一命名口径，用户改名即可恢复。
 */
export function matchArchivePreClearPath(archiveFile: string, nowMs: number): string {
  return `${archiveFile.replace(/\.jsonl$/i, '')}.pre-clear-${nowMs}.jsonl`;
}

/** pending-matches.json → pending-matches.pre-clear-<ts>.json */
export function matchPendingPreClearPath(pendingFile: string, nowMs: number): string {
  const dir = path.dirname(pendingFile);
  const base = path.basename(pendingFile).replace(/\.json$/i, '');
  return path.join(dir, `${base}.pre-clear-${nowMs}.json`);
}

export function matchClearJournalPath(file: string): string {
  return path.join(path.dirname(file), 'matches.clear-journal.json');
}

type MatchClearJournal = {
  v: 1;
  phase: 'mutating';
  snapshotBackup?: string;
  walBackup?: string;
  archiveBackup?: string;
  pendingBackup?: string;
};

function restoreFileFromBackup(dest: string, backup?: string): void {
  if (!dest || !backup || !fs.existsSync(backup)) return;
  // 读后直写，避免 copyFileSync 在部分平台/mock 下走 rename 撞上 WAL 故障注入
  fs.writeFileSync(dest, fs.readFileSync(backup));
}
/** 读盘失败 / 损坏未备份时 clearAll 拒绝执行的可判别错误前缀（磁盘可能还有内存里没有的历史） */
export const MATCH_STORE_UNPROTECTED = 'match-store-unprotected';
/** summary() 记忆化缓存条数上限（按筛选键） */
const SUMMARY_CACHE_MAX = 16;
const DECK_STATS_CACHE_MAX = 64;

export interface DeckStats {
  /** 始终基于活动集，不复用战绩页当前筛选 */
  scope: 'active';
  activeLimit: number;
  listKey: string;
  w: number;
  l: number;
  tied: number;
  total: number;
  rate: number;
  byOpp: Record<string, MatchSummaryBucket>;
  /** 命中记录里有多少是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配 */
  byNameCount: number;
}
const FINGERPRINT_CACHE_MAX = 4096;

type MatchWalOp =
  | { op: 'append'; rec: MatchRecord }
  | { op: 'note'; key: string; note: string }
  | { op: 'note'; ts: number; note: string }
  | { op: 'sidecar'; key: string; bgRating?: number; rank?: NonNullable<MatchRecord['rank']> }
  /** 已归档并移出活动集的记录键；重放时按键移除，不再重复归档 */
  | { op: 'trim'; keys: string[] }
  /** v1 检查点：全量 sha256（旧 WAL 兼容读，不再产生） */
  | { op: 'checkpoint'; snapshotHash: string }
  /**
   * v2 检查点（D6）：用「记录条数 + 快照字节数」代替全量 stableStringify + sha256。
   * 快照正文就是 compact 里那一次 JSON.stringify 的产物，字节数顺手就有；
   * 启动时只需一次 statSync 即可判定「磁盘快照就是这个检查点写下的那份」。
   * 任何改动（含 setNote 这种只改一个字段的）都会改变字节数，误判方向也只会是
   * 「多重放一遍 WAL」——重放本身幂等，不会丢数据。
   */
  | { op: 'checkpoint'; v: 2; count: number; bytes: number };

/** 启动 catchup 时侧车尚未就绪；只补最近结束、且缺分数的对局 */
export const SIDECAR_ENRICH_MAX_AGE_MS = 10 * 60 * 1000;
export const SIDECAR_ENRICH_PENDING_CAP = 20;

export type SidecarEnrichKind = 'bg' | 'ladder';

export type PendingSidecarEnrichment = {
  key: string;
  kind: SidecarEnrichKind;
  formatType?: string;
  /**
   * 入队时刻（P2-20）：出队侧据此按与入队同一个 SIDECAR_ENRICH_MAX_AGE_MS 窗口丢弃过期条目。
   * 缺省视为过期——补录窗口内的条目一律由 stampSidecarEnrichment 打上时间戳。
   */
  enqueuedAt?: number;
};

/** 入队打时间戳（P2-20）：已带 enqueuedAt 的原样保留（重投 / 测试注入）。 */
export function stampSidecarEnrichment(
  item: PendingSidecarEnrichment,
  nowMs: number = Date.now(),
): PendingSidecarEnrichment {
  return item.enqueuedAt != null ? item : { ...item, enqueuedAt: nowMs };
}

/**
 * 出队前按补录窗口分流（P2-20）：入队有 10 分钟窗口、出队却完全不看时间，
 * 于是一条两小时前的战棋对局会被后来某一帧读到的 MMR 补写上去，且「已有值不覆盖」
 * 让这个错值永久固化。窗口口径必须入队出队一致：超时直接丢弃，而不是无限期保留。
 */
export function partitionSidecarEnrichment<T extends { enqueuedAt?: number }>(
  queue: readonly T[],
  now: number,
  maxAgeMs = SIDECAR_ENRICH_MAX_AGE_MS,
): { live: T[]; expired: T[] } {
  const live: T[] = [];
  const expired: T[] = [];
  for (const item of queue) {
    const at = item.enqueuedAt;
    const fresh = typeof at === 'number' && Number.isFinite(at) && at <= now && now - at < maxAgeMs;
    (fresh ? live : expired).push(item);
  }
  return { live, expired };
}

/** 结束不足 10 分钟且对应分数缺失才登记，避免把整份历史塞进补写队列 */
export function shouldEnqueueSidecarEnrichment(opts: {
  endedAt: number;
  now: number;
  kind: SidecarEnrichKind;
  bgRating?: number;
  rank?: MatchRecord['rank'];
}): boolean {
  if (!Number.isFinite(opts.endedAt) || !Number.isFinite(opts.now)) return false;
  const age = opts.now - opts.endedAt;
  if (age < 0 || age >= SIDECAR_ENRICH_MAX_AGE_MS) return false;
  if (opts.kind === 'bg') {
    return !(
      typeof opts.bgRating === 'number' &&
      Number.isFinite(opts.bgRating) &&
      opts.bgRating > 0
    );
  }
  return opts.rank == null;
}

/** 同 id 不重复；超出上限丢最旧，防进程内无限膨胀 */
export function enqueuePendingSidecarEnrichment<T extends { key: string }>(
  list: readonly T[],
  item: T,
  cap = SIDECAR_ENRICH_PENDING_CAP,
): T[] {
  if (list.some((row) => row.key === item.key)) return [...list];
  const next = list.concat(item);
  return next.length > cap ? next.slice(-cap) : next;
}

function cleanString(value: unknown, max = 10_000): string | undefined {
  return typeof value === 'string' ? value.slice(0, max) : undefined;
}

const MATCH_RESULTS = new Set(['WON', 'LOST', 'TIED']);

function sanitizeMatchResult(raw: string): 'WON' | 'LOST' | 'TIED' | undefined {
  return MATCH_RESULTS.has(raw) ? (raw as 'WON' | 'LOST' | 'TIED') : undefined;
}

function sanitizeMatchRecord(raw: unknown): MatchRecord | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const v = raw as Record<string, unknown>;
  if (typeof v.ts !== 'number' || !Number.isFinite(v.ts) || typeof v.result !== 'string') {
    return null;
  }
  const played = (value: unknown) => {
    if (!Array.isArray(value)) return undefined;
    return value
      .filter(
        (item): item is Record<string, unknown> =>
          !!item && typeof item === 'object' && !Array.isArray(item),
      )
      .filter(
        (item) =>
          typeof item.cardId === 'string' &&
          typeof item.name === 'string' &&
          typeof item.count === 'number' &&
          Number.isFinite(item.count),
      )
      .slice(0, 500)
      .map((item) => ({
        cardId: String(item.cardId).slice(0, 200),
        name: String(item.name).slice(0, 500),
        count: Math.max(0, Math.floor(Number(item.count))),
      }));
  };
  const finite = (value: unknown, fallback = 0) =>
    typeof value === 'number' && Number.isFinite(value) ? value : fallback;
  const gameType = cleanString(v.gameType, 100);
  const sourceKey = cleanString(v.sourceKey, 128);
  const formatType = cleanString(v.formatType, 100);
  const myClass = cleanString(v.myClass, 100);
  const oppClass = cleanString(v.oppClass, 100);
  const myName = cleanString(v.myName, 500);
  const oppName = cleanString(v.oppName, 500);
  const deckName = cleanString(v.deckName, 500);
  const deckCode = cleanString(v.deckCode, 20_000);
  const myPlayed = played(v.myPlayed);
  const oppPlayed = played(v.oppPlayed);
  const timeline = (() => {
    if (!Array.isArray(v.timeline)) return undefined;
    return v.timeline
      .filter(
        (item): item is Record<string, unknown> =>
          !!item && typeof item === 'object' && !Array.isArray(item),
      )
      .filter(
        (item) =>
          (item.side === 'me' || item.side === 'opp') &&
          typeof item.turn === 'number' &&
          Number.isFinite(item.turn) &&
          typeof item.cardId === 'string' &&
          typeof item.name === 'string',
      )
      .slice(0, 400)
      .map((item) => ({
        turn: Math.max(0, Math.floor(Number(item.turn))),
        side: item.side as 'me' | 'opp',
        cardId: String(item.cardId).slice(0, 200),
        name: String(item.name).slice(0, 500),
      }));
  })();
  const note = cleanString(v.note, 100_000);
  const bgHeroCardId = cleanString(v.bgHeroCardId, 200);
  const bgHeroName = cleanString(v.bgHeroName, 500);
  const result = sanitizeMatchResult(v.result);
  if (!result) return null;
  return {
    ts: v.ts,
    ...(sourceKey !== undefined ? { sourceKey } : {}),
    result,
    turns: Math.max(0, Math.floor(finite(v.turns))),
    durationSec: Math.max(0, Math.floor(finite(v.durationSec))),
    ...(gameType !== undefined ? { gameType } : {}),
    ...(formatType !== undefined ? { formatType } : {}),
    ...(typeof v.scenarioId === 'number' && Number.isFinite(v.scenarioId)
      ? { scenarioId: v.scenarioId }
      : {}),
    ...(myClass !== undefined ? { myClass } : {}),
    ...(oppClass !== undefined ? { oppClass } : {}),
    ...(myName !== undefined ? { myName } : {}),
    ...(oppName !== undefined ? { oppName } : {}),
    ...(deckName !== undefined ? { deckName } : {}),
    ...(deckCode !== undefined ? { deckCode } : {}),
    ...(myPlayed !== undefined ? { myPlayed } : {}),
    ...(oppPlayed !== undefined ? { oppPlayed } : {}),
    ...(timeline !== undefined ? { timeline } : {}),
    ...(note !== undefined ? { note } : {}),
    ...(typeof v.bgPlace === 'number' && Number.isFinite(v.bgPlace)
      ? { bgPlace: Math.max(1, Math.min(8, Math.floor(v.bgPlace))) }
      : {}),
    ...(bgHeroCardId !== undefined ? { bgHeroCardId } : {}),
    ...(bgHeroName !== undefined ? { bgHeroName } : {}),
    ...(typeof v.bgRating === 'number' && Number.isFinite(v.bgRating)
      ? { bgRating: Math.max(0, Math.min(30_000, Math.floor(v.bgRating))) }
      : {}),
    ...((): { bgLastCombat?: NonNullable<MatchRecord['bgLastCombat']> } => {
      const parsed = parseBgBoardExport(v.bgLastCombat);
      if (!parsed) return {};
      const { v: _ver, ...combat } = parsed;
      return { bgLastCombat: combat };
    })(),
    ...((): { rank?: NonNullable<MatchRecord['rank']> } => {
      const rank = sanitizeMatchRank(v.rank);
      return rank ? { rank } : {};
    })(),
    ...(v.coinPlay === 'coin' || v.coinPlay === 'play' ? { coinPlay: v.coinPlay } : {}),
  };
}

function sanitizeMatchRank(raw: unknown): NonNullable<MatchRecord['rank']> | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const src = raw as Record<string, unknown>;
  const clamp = (n: unknown, min: number, max: number): number | undefined => {
    if (typeof n !== 'number' || !Number.isFinite(n)) return undefined;
    return Math.min(max, Math.max(min, Math.floor(n)));
  };
  const league = clamp(src.league, 0, 10);
  const stars = clamp(src.stars, 0, 10);
  const legend = clamp(src.legend, 1, 20_000);
  if (league == null && stars == null && legend == null) return undefined;
  return {
    ...(league != null ? { league } : {}),
    ...(stars != null ? { stars } : {}),
    ...(legend != null ? { legend } : {}),
  };
}

function likelySameLegacyMatch(legacy: MatchRecord, incoming: MatchRecord): boolean {
  const compatible = (left: unknown, right: unknown) =>
    left == null || right == null || left === right;
  return (
    !legacy.sourceKey &&
    !!incoming.sourceKey &&
    Math.abs(legacy.ts - incoming.ts) <= 30_000 &&
    legacy.result === incoming.result &&
    legacy.turns === incoming.turns &&
    compatible(legacy.gameType, incoming.gameType) &&
    compatible(legacy.formatType, incoming.formatType) &&
    compatible(legacy.deckCode, incoming.deckCode) &&
    compatible(legacy.oppName, incoming.oppName) &&
    compatible(legacy.myClass, incoming.myClass) &&
    compatible(legacy.oppClass, incoming.oppClass)
  );
}

function matchIdentityPayload(record: MatchRecord): string {
  return JSON.stringify([
    record.ts,
    record.result,
    record.turns,
    record.durationSec,
    record.gameType,
    record.formatType,
    record.scenarioId,
    record.myClass,
    record.oppClass,
    record.myName,
    record.oppName,
    record.deckName,
    record.deckCode,
    record.myPlayed,
    record.oppPlayed,
    record.bgPlace,
    record.bgHeroCardId,
    record.bgHeroName,
  ]);
}

function sameMatchFingerprint(left: MatchRecord, right: MatchRecord): boolean {
  return (
    matchIdentityPayload(left) === matchIdentityPayload(right) &&
    JSON.stringify(left.timeline ?? null) === JSON.stringify(right.timeline ?? null)
  );
}

function sameStableSourceMatch(left: MatchRecord, right: MatchRecord): boolean {
  const compatible = (a: unknown, b: unknown) => a == null || b == null || a === b;
  return (
    Math.abs(left.ts - right.ts) <= 30_000 &&
    left.result === right.result &&
    left.turns === right.turns &&
    compatible(left.gameType, right.gameType) &&
    compatible(left.formatType, right.formatType) &&
    compatible(left.bgHeroCardId, right.bgHeroCardId) &&
    compatible(left.myClass, right.myClass) &&
    compatible(left.oppClass, right.oppClass) &&
    compatible(left.oppName, right.oppName) &&
    compatible(left.deckCode, right.deckCode)
  );
}

function collisionFamilyPrefix(sourceKey: string): string {
  const rootHash = createHash('sha256').update(sourceKey, 'utf8').digest('hex').slice(0, 16);
  return `collision:v2:${rootHash}:`;
}

function collisionSourceKey(record: MatchRecord, rootSourceKey: string): string {
  const identityHash = createHash('sha256')
    .update(`${rootSourceKey}\0${matchIdentityPayload(record)}`, 'utf8')
    .digest('hex');
  return `${collisionFamilyPrefix(rootSourceKey)}${identityHash}`;
}

/**
 * 键序无关的 JSON 序列化（D-26）：setNote / mergeReplayInto 会让对象键序漂移，
 * 直接 JSON.stringify 会使 checkpoint 哈希对等价快照不相等。语义对齐 JSON.stringify：
 * undefined / 函数属性跳过，数组里的 undefined 写成 null。
 */
export function stableStringify(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? 'null';
  if (Array.isArray(value)) {
    return `[${value.map((item) => (item === undefined ? 'null' : stableStringify(item))).join(',')}]`;
  }
  const obj = value as Record<string, unknown>;
  const parts: string[] = [];
  for (const key of Object.keys(obj).sort()) {
    const v = obj[key];
    if (v === undefined || typeof v === 'function') continue;
    parts.push(`${JSON.stringify(key)}:${stableStringify(v)}`);
  }
  return `{${parts.join(',')}}`;
}

function recordsSnapshotHash(records: readonly MatchRecord[]): string {
  return createHash('sha256').update(stableStringify(records), 'utf8').digest('hex');
}

const fingerprintCache = new Map<string, string | undefined>();

/** deckListFingerprint 记忆化（D-10）：5000 条 summary 每次解码全部卡组码 65 ms → memo 后 <1 ms */
function deckListFingerprintMemo(code: string): string | undefined {
  if (fingerprintCache.has(code)) return fingerprintCache.get(code);
  const fp = deckListFingerprint(code);
  if (fingerprintCache.size >= FINGERPRINT_CACHE_MAX) {
    fingerprintCache.delete(fingerprintCache.keys().next().value!);
  }
  fingerprintCache.set(code, fp);
  return fp;
}

/** 已按 ts 降序的记录求连胜/连败；与 matchRecord.matchStreakFrom 同口径但不再重复排序 */
function streakOfNewestFirst(
  newest: readonly { result: string }[],
): { result: 'WON' | 'LOST'; count: number } | undefined {
  const first = newest[0]?.result;
  if (first !== 'WON' && first !== 'LOST') return undefined;
  let count = 0;
  for (const m of newest) {
    if (m.result !== first) break;
    count++;
  }
  return count ? { result: first, count } : undefined;
}

/**
 * 追加归档（D-01）：一次 O_APPEND 写入 + fsync；批次前置换行隔离上次崩溃可能留下的半行
 * （JSONL 读取方跳过空行即可）。抛错表示未写入，调用方不得裁剪。
 */
export function appendMatchArchive(file: string, records: readonly MatchRecord[]): void {
  if (records.length === 0) return;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const fd = fs.openSync(file, 'a');
  try {
    const size = fs.fstatSync(fd).size;
    const body = records.map((rec) => `${JSON.stringify(rec)}\n`).join('');
    const payload = Buffer.from(size > 0 ? `\n${body}` : body, 'utf8');
    let offset = 0;
    while (offset < payload.length) {
      offset += fs.writeSync(fd, payload, offset, payload.length - offset);
    }
    fs.fsyncSync(fd);
  } finally {
    fs.closeSync(fd);
  }
}

/** 读取归档文件（工具 / 测试用）：跳过空行与半行。 */
export function readMatchArchive(file: string): MatchRecord[] {
  let text: string;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch {
    return [];
  }
  const out: MatchRecord[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    try {
      const rec = sanitizeMatchRecord(JSON.parse(line));
      if (rec) out.push(rec);
    } catch {
      /* 半行：跳过 */
    }
  }
  return out;
}

/** 本地时区 ISO 8601（带偏移），与按月分组的本地日历口径一致（D-33） */
export function formatLocalIso(ts: number): string {
  const d = new Date(ts);
  if (!Number.isFinite(d.getTime())) return '';
  const pad = (n: number, w = 2) => String(n).padStart(w, '0');
  const offset = -d.getTimezoneOffset();
  const sign = offset >= 0 ? '+' : '-';
  const abs = Math.abs(offset);
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` +
    `T${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}` +
    `${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`
  );
}

const CSV_HEADERS = [
  'time',
  'gameType',
  'formatType',
  'myClass',
  'oppClass',
  'oppName',
  'result',
  'turns',
  'durationSec',
  'deckName',
  'deckCode',
  'coinPlay',
  // 战棋名次 / MMR、构筑段位与用户笔记：此前只存不导，导出件里整段缺失
  'bgPlace',
  'bgRating',
  'rankLeague',
  'rankStars',
  'rankLegend',
  'note',
] as const;

/** CSV 字段转义：含逗号/引号/换行时用双引号包裹，引号翻倍 */
function csvEscape(v: string): string {
  // 电子表格会把 = + - @ 前缀（含前置空白/控制符）当公式；前置单引号强制按文本解释。
  const formula = /^[\u0000-\u0020]*[=+\-@]/.test(v);
  const safe = formula ? `'${v}` : v;
  if (formula || /[",\r\n]/.test(safe)) return `"${safe.replace(/"/g, '""')}"`;
  return safe;
}

/** 将战绩导出为 UTF-8 CSV（带 BOM），便于 Excel 打开。是否含归档由调用方决定（D4）。 */
export function matchesToCsv(records: readonly MatchRecord[]): string {
  const lines: string[] = [CSV_HEADERS.join(',')];
  for (const m of records) {
    const row = [
      formatLocalIso(m.ts),
      m.gameType ?? '',
      m.formatType ?? '',
      m.myClass ?? '',
      m.oppClass ?? '',
      m.oppName ?? '',
      m.result ?? '',
      String(m.turns ?? ''),
      String(m.durationSec ?? ''),
      m.deckName ?? '',
      m.deckCode ?? '',
      m.coinPlay ?? '',
      m.bgPlace ?? '',
      m.bgRating ?? '',
      m.rank?.league ?? '',
      m.rank?.stars ?? '',
      m.rank?.legend ?? '',
      m.note ?? '',
    ].map((c) => csvEscape(String(c)));
    lines.push(row.join(','));
  }
  return `\ufeff${lines.join('\n')}\n`;
}

export interface MatchFilter {
  gameType?: string;
  myClass?: string;
  result?: string;
  oppName?: string;
  formatType?: string;
  month?: string;
  oppClass?: string;
  note?: string;
  coinPlay?: string;
  duration?: string;
}

/** 单条记录是否命中筛选；页 / 汇总 / CSV 导出共用一处口径 */
export function matchesFilter(record: MatchRecord, filter?: MatchFilter): boolean {
  if (filter?.gameType && record.gameType !== filter.gameType) return false;
  if (filter?.myClass && record.myClass !== filter.myClass) return false;
  if (filter?.result && record.result !== filter.result) return false;
  if (filter?.oppName && !matchOppNameHits(record.oppName, filter.oppName)) return false;
  if (filter?.formatType && record.formatType !== filter.formatType) return false;
  if (filter?.month && matchMonthKey(record.ts) !== filter.month) return false;
  if (filter?.oppClass && record.oppClass !== filter.oppClass) return false;
  if (filter?.note && !matchNoteHits(record.note, filter.note)) return false;
  if (filter?.coinPlay && record.coinPlay !== filter.coinPlay) return false;
  if (filter?.duration && matchDurationBucket(record.durationSec) !== filter.duration) return false;
  return true;
}

export function matchRecordKey(record: MatchRecord): string {
  if (record.sourceKey) return `source:${record.sourceKey}`;
  return `legacy:${createHash('sha256').update(matchIdentityPayload(record), 'utf8').digest('hex')}`;
}

function recordMatchesKey(record: MatchRecord, key: string): boolean {
  return matchRecordKey(record) === key || (!record.sourceKey && key === `ts:${record.ts}`);
}

function addSummaryResult(bucket: MatchSummaryBucket, result: string): void {
  bucket.total++;
  if (result === 'WON') bucket.w++;
  else if (result === 'LOST') bucket.l++;
  else if (result === 'TIED') bucket.tied++;
}

function summaryBucket(): MatchSummaryBucket {
  return { w: 0, l: 0, tied: 0, total: 0 };
}

function summaryDictionary<T>(): Record<string, T> {
  return Object.create(null) as Record<string, T>;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export class MatchStore {
  private records: MatchRecord[] = [];
  private walFile: string;
  private archiveFile: string;
  private walOps = 0;
  /**
   * 本次启动未能得到「磁盘上已被安全保留」的完整活动集：快照 I/O 读失败、根级损坏、
   * 元素级损坏但未能备份+重写，或 WAL 读失败（非 ENOENT）。置位后 compact 只追加 WAL，
   * 绝不用不完整内存覆盖磁盘历史，也不清空尚未重放的 WAL。
   */
  private snapshotLoadFailed = false;
  /** 磁盘可能还有内存里没有、也没有备份的历史（读失败 / 损坏且备份失败）：clearAll 拒绝执行 */
  private snapshotUnprotected = false;
  private issueList: StoreIssue[] = [];
  /** 任何内存变更递增；summary() 记忆化据此失效 */
  private revision = 0;
  private summaryCache = new Map<string, MatchSummary>();
  private deckStatsCache = new Map<string, DeckStats>();
  private pendingFile: string | undefined;
  /** 归档记录的惰性缓存（D4）：按归档文件字节数失效；只有用户显式要「含归档」才建 */
  private archiveCache: { size: number; records: MatchRecord[] } | null = null;
  private archiveIndexCache: MatchArchiveIndex | null = null;

  constructor(
    private file: string,
    opts?: { pendingFile?: string },
  ) {
    this.pendingFile = opts?.pendingFile;
    this.walFile = `${file}.wal`;
    this.archiveFile = matchArchivePath(file);
    this.recoverInterruptedClear();
    // L-27：清理上次崩溃遗留的原子写临时文件（只清本文件、非本进程、超龄的）
    cleanupStaleTempFiles(path.dirname(file), { baseName: path.basename(file) });
    // 根不是数组（{} / null / 半截 JSON）时回退空数组并备份坏文件；
    // 元素级损坏（D-02）先复制备份、再用清洗结果重写原文件，并向状态页透出。
    this.records = readJsonArraySafe<MatchRecord>(
      file,
      [],
      (error) => {
        this.snapshotLoadFailed = true;
        this.snapshotUnprotected = true;
        this.noteIssue({ kind: 'read-error', detail: errorMessage(error) });
      },
      {
        element: sanitizeMatchRecord,
        rewrite: true,
        indent: 1,
        onCorrupt: (info) => this.onSnapshotCorrupt(info),
      },
    );
    this.replayWal();
    // D-01 升级路径：旧版本可能留下 2000–5000 条。读入后先归档、再压缩快照，
    // 让磁盘立刻反映裁剪结果，避免下次启动重复归档同一批。
    if (this.trimToCap() && !this.snapshotLoadFailed) {
      try {
        this.compact();
      } catch (error) {
        this.noteIssue({ kind: 'persist-failed', detail: errorMessage(error) });
      }
    }
  }

  private onSnapshotCorrupt(info: JsonCorruptInfo): void {
    if (info.kind === 'elements') {
      // 备份 + 重写都成功：磁盘已是清洗后的合法快照，可正常运行；否则本次启动只追加 WAL
      if (!info.backup || !info.rewritten) this.snapshotLoadFailed = true;
      if (!info.backup) this.snapshotUnprotected = true;
    } else {
      // 根级损坏：原文件已改名让位。本次启动禁止 compact，用户可把 .corrupt 改回原名后重启，
      // WAL 会在其上重放本次新增对局（恢复入口）。
      this.snapshotLoadFailed = true;
      if (!info.backup) this.snapshotUnprotected = true;
    }
    this.noteIssue({
      kind: 'corrupt',
      ...(info.backup ? { backup: path.basename(info.backup) } : {}),
      ...(info.dropped !== undefined ? { dropped: info.dropped } : {}),
      ...(info.total !== undefined ? { total: info.total } : {}),
    });
  }

  private noteIssue(issue: Omit<StoreIssue, 'store' | 'ts'>): void {
    this.issueList = this.issueList.filter((item) => item.kind !== issue.kind);
    this.issueList.push({ store: 'matches', ts: Date.now(), ...issue });
  }

  private clearIssue(kind: StoreIssue['kind']): void {
    this.issueList = this.issueList.filter((item) => item.kind !== kind);
  }

  /** 本次启动以来的存档问题（损坏已备份 / 读失败 / 归档失败 / 落盘失败）；供状态页透出 */
  issues(): StoreIssue[] {
    return this.issueList.map((item) => ({ ...item }));
  }

  /** 归档文件路径（只追加；page / summary / CSV 不读它） */
  archivePath(): string {
    return this.archiveFile;
  }

  /** 最近一次 clearAll 写出的归档备份路径（P2-19）；没有归档可清时 undefined。 */
  lastClearArchiveBackup: string | undefined;
  lastClearSteps: string[] = [];
  lastClearBackups: string[] = [];
  lastClearError: string | undefined;

  private recoverInterruptedClear(): void {
    const journalFile = matchClearJournalPath(this.file);
    if (!fs.existsSync(journalFile)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(journalFile, 'utf8')) as MatchClearJournal;
      if (raw?.v === 1 && raw.phase === 'mutating') {
        restoreFileFromBackup(this.file, raw.snapshotBackup);
        restoreFileFromBackup(this.walFile, raw.walBackup);
        restoreFileFromBackup(this.archiveFile, raw.archiveBackup);
        if (this.pendingFile) restoreFileFromBackup(this.pendingFile, raw.pendingBackup);
      }
    } catch {
      /* 日志损坏时仍删 journal，避免启动死循环 */
    }
    try {
      fs.rmSync(journalFile, { force: true });
    } catch {
      /* ignore */
    }
  }

  private bumpRevision(): void {
    this.revision++;
    this.summaryCache.clear();
    this.deckStatsCache.clear();
    // 归档缓存按文件字节数自失效，这里不必清；清空战绩走 clearAll 显式重置
  }

  /**
   * 活动集只读视图（D11）。此前返回内部数组本身：任一调用方 sort/splice 都会当场破坏
   * page() 依赖的「按 ts 升序」不变量，而 10 处调用里没有一处需要可变数组。
   * 返回类型也收成 ReadonlyArray，让「想改」在编译期就被挡住。
   */
  list(): readonly MatchRecord[] {
    return [...this.records];
  }

  /* ------------------------------------------------------------------
   * 归档可查（D4）：此前归档只写不读，超过 2000 局的历史在 UI/摘要/CSV 里彻底消失
   * ---------------------------------------------------------------- */

  private archiveSize(): number {
    try {
      return fs.statSync(this.archiveFile).size;
    } catch {
      return 0;
    }
  }

  /**
   * 归档按月聚合索引：归档是 append-only 的，size 即指纹，命中就不必重读整份 JSONL。
   * 索引缺失 / 版本不符 / size 对不上时顺序读一遍重建并写回（best-effort）。
   */
  archiveIndex(): MatchArchiveIndex {
    const size = this.archiveSize();
    if (size === 0) {
      this.archiveIndexCache = emptyArchiveIndex();
      return this.archiveIndexCache;
    }
    if (this.archiveIndexCache?.size === size) return this.archiveIndexCache;
    const indexFile = matchArchiveIndexPath(this.archiveFile);
    if (!this.archiveCache || this.archiveCache.size !== size) {
      try {
        const onDisk = decodeArchiveIndex(fs.readFileSync(indexFile, 'utf8'));
        if (onDisk && onDisk.size === size) {
          this.archiveIndexCache = onDisk;
          return onDisk;
        }
      } catch {
        /* 索引缺失 / 不可读：重建 */
      }
    }
    const index = archiveIndexFrom(this.archiveRecords(), size);
    this.archiveIndexCache = index;
    try {
      writeJsonAtomic(indexFile, index);
    } catch (error) {
      // 索引只是加速件，写不进去不影响本次查询
      this.noteIssue({ kind: 'persist-failed', detail: `archive index: ${errorMessage(error)}` });
    }
    return index;
  }

  /** 归档局数（不读全文，只看索引） */
  archivedCount(): number {
    return this.archiveIndex().total;
  }

  /** 归档按月胜负（战绩页「含归档」月份筛选与摘要用） */
  archiveMonths(): Record<string, MatchSummaryBucket> {
    return { ...this.archiveIndex().months };
  }

  /** 惰性读全份归档；按 size 记忆化，避免翻页/摘要/CSV 各读一遍 */
  private archiveRecords(): readonly MatchRecord[] {
    const size = this.archiveSize();
    if (size === 0) return [];
    if (this.archiveCache?.size === size) return this.archiveCache.records;
    const records = readMatchArchive(this.archiveFile).sort((a, b) => a.ts - b.ts);
    this.archiveCache = { size, records };
    return records;
  }

  /** 归档 + 活动集，按 ts 升序拼接（归档整体早于活动集；仍各自排序保证不变量） */
  private recordsInScope(includeArchived: boolean): readonly MatchRecord[] {
    if (!includeArchived) return this.records;
    const archived = this.archiveRecords();
    if (archived.length === 0) return this.records;
    return [...archived, ...this.records];
  }

  /** CSV / 工具用：按需含归档的全量记录（副本，调用方可自由排序） */
  allRecords(opts?: { includeArchived?: boolean }): MatchRecord[] {
    return [...this.recordsInScope(!!opts?.includeArchived)];
  }

  /**
   * 清空全部对局记录（含 WAL 与归档），返回删除条数。
   * 顺序按「保护先于破坏」（§3.1 / M-01）：
   *   归档备份 → 归档清空 → 快照写空 → WAL 写空 → 改内存；
   * 归档备份失败即抛错放弃（此时磁盘一字未动），WAL 失败则回滚快照并抛错，内存不变。
   * 磁盘可能还有内存里没有、也没备份的历史时（读失败 / 损坏未备份）拒绝执行。
   *
   * P2-19：此前 clearAll 完全不碰 matches.archive.jsonl，超过 2000 条被滚动归档的历史
   *（含每个对手的完整 BattleTag）会原封留在 userData 里，与「清除全部本地战绩」的承诺不符，
   * 随后一次 backup-data 还会把这份「已清除」的历史打进备份包。
   */
  clearAll(): number {
    if (this.snapshotUnprotected) {
      throw new Error(`${MATCH_STORE_UNPROTECTED}: snapshot could not be read or backed up`);
    }
    const prev = this.records;
    const n = prev.length;
    const ts = Date.now();
    this.lastClearArchiveBackup = undefined;
    this.lastClearSteps = [];
    this.lastClearBackups = [];
    this.lastClearError = undefined;
    const journal: MatchClearJournal = { v: 1, phase: 'mutating' };
    const restoreCopies: string[] = [];
    const journalFile = matchClearJournalPath(this.file);
    const rollback = (): void => {
      restoreFileFromBackup(this.file, journal.snapshotBackup);
      restoreFileFromBackup(this.walFile, journal.walBackup);
      restoreFileFromBackup(this.archiveFile, journal.archiveBackup);
      if (this.pendingFile) restoreFileFromBackup(this.pendingFile, journal.pendingBackup);
    };
    try {
      if (fs.existsSync(this.archiveFile)) {
        const backup = matchArchivePreClearPath(this.archiveFile, ts);
        fs.copyFileSync(this.archiveFile, backup, fs.constants.COPYFILE_EXCL);
        this.lastClearArchiveBackup = backup;
        this.lastClearBackups.push(backup);
        this.lastClearSteps.push('archive-backup');
        const restore = `${this.archiveFile}.clear-restore-${ts}`;
        fs.copyFileSync(this.archiveFile, restore, fs.constants.COPYFILE_EXCL);
        journal.archiveBackup = restore;
        restoreCopies.push(restore);
      }
      if (fs.existsSync(this.file) || prev.length) {
        const restore = `${this.file}.clear-restore-${ts}`;
        if (fs.existsSync(this.file)) {
          fs.copyFileSync(this.file, restore, fs.constants.COPYFILE_EXCL);
        } else {
          writeJsonAtomic(restore, prev, 1);
        }
        journal.snapshotBackup = restore;
        restoreCopies.push(restore);
      }
      if (fs.existsSync(this.walFile)) {
        const restore = `${this.walFile}.clear-restore-${ts}`;
        fs.copyFileSync(this.walFile, restore, fs.constants.COPYFILE_EXCL);
        journal.walBackup = restore;
        restoreCopies.push(restore);
      }
      if (this.pendingFile && fs.existsSync(this.pendingFile)) {
        const backup = matchPendingPreClearPath(this.pendingFile, ts);
        fs.copyFileSync(this.pendingFile, backup, fs.constants.COPYFILE_EXCL);
        this.lastClearBackups.push(backup);
        this.lastClearSteps.push('pending-backup');
        const restore = `${this.pendingFile}.clear-restore-${ts}`;
        fs.copyFileSync(this.pendingFile, restore, fs.constants.COPYFILE_EXCL);
        journal.pendingBackup = restore;
        restoreCopies.push(restore);
      }
      writeJsonAtomic(journalFile, journal, 1);
      this.lastClearSteps.push('journal');
      if (journal.archiveBackup) {
        writeFileAtomic(this.archiveFile, '');
        this.lastClearSteps.push('archive-clear');
      }
      writeJsonAtomic(this.file, [], 1);
      this.lastClearSteps.push('snapshot');
      try {
        writeFileAtomic(this.walFile, '');
        this.lastClearSteps.push('wal');
      } catch (error) {
        rollback();
        this.lastClearError = errorMessage(error);
        throw error;
      }
      if (this.pendingFile && fs.existsSync(this.pendingFile)) {
        writeJsonAtomic(this.pendingFile, { v: 1, pending: [], failed: [] }, 1);
        this.lastClearSteps.push('pending');
      }
      this.records = [];
      this.snapshotLoadFailed = false;
      this.walOps = 0;
      this.archiveCache = null;
      this.archiveIndexCache = null;
      try {
        fs.rmSync(matchArchiveIndexPath(this.archiveFile), { force: true });
      } catch {
        /* 索引残留会在下次 archiveIndex() 因 size 不符而重建 */
      }
      this.bumpRevision();
      try {
        fs.rmSync(journalFile, { force: true });
      } catch {
        /* journal 残留会在下次启动按 done 后的缺省路径删除 */
      }
      for (const extra of restoreCopies) {
        try {
          fs.rmSync(extra, { force: true });
        } catch {
          /* 恢复副本清不掉不影响已提交的空库 */
        }
      }
      return n;
    } catch (error) {
      this.lastClearError = errorMessage(error);
      rollback();
      try {
        writeJsonAtomic(this.file, prev, 1);
      } catch {
        /* 磁盘恢复副本已尽量还原；内存仍是 prev */
      }
      try {
        fs.rmSync(journalFile, { force: true });
      } catch {
        /* ignore */
      }
      throw error;
    }
  }

  /**
   * 从最新记录向前分页；records 保持时间升序，便于客户端前置拼接。只基于活动集。
   * 游标优先（R-28）：before 是客户端已持有的最旧记录键（matchRecordKey；旧记录可用 ts:<ts>），
   * 命中则严格取它之前的 limit 条，活动集在两页之间追加新局也不会重叠或错位；
   * 未命中（记录已归档 / 被清空 / 键漂移）回退到「从尾部倒数 offset」的旧语义。
   */
  page(
    offset = 0,
    limit = MATCH_PAGE_DEFAULT_LIMIT,
    filter?: MatchFilter,
    before?: string,
    opts?: { includeArchived?: boolean },
  ): { records: MatchRecord[]; total: number; archived?: number } {
    const safeOffset = Math.max(0, Math.floor(Number(offset) || 0));
    const rawLimit = Number(limit);
    const safeLimit = Math.max(
      1,
      Math.min(
        MATCH_PAGE_MAX_LIMIT,
        Number.isFinite(rawLimit) ? Math.floor(rawLimit) : MATCH_PAGE_DEFAULT_LIMIT,
      ),
    );
    // D4：勾了「含归档」才把归档拼进来——不勾就一行都不读，翻页仍是纯内存操作
    const includeArchived = !!opts?.includeArchived;
    const scope = this.recordsInScope(includeArchived);
    const records = filter ? scope.filter((record) => matchesFilter(record, filter)) : scope;
    let end = Math.max(0, records.length - safeOffset);
    if (before) {
      // 游标通常在尾部附近（客户端缓存的是最新 N 条），从尾部倒着找
      for (let i = records.length - 1; i >= 0; i--) {
        if (recordMatchesKey(records[i], before)) {
          end = i;
          break;
        }
      }
    }
    const start = Math.max(0, end - safeLimit);
    return {
      records: records.slice(start, end),
      total: records.length,
      // 不含归档时也把归档局数告诉前端，「加载更早」才知道后面还有东西可翻
      ...(includeArchived ? {} : { archived: this.archivedCount() }),
    };
  }

  /**
   * 汇总统计。byClass/vsClass/months/byDeck 均只统计筛选后的记录（同一口径）；
   * facets 刻意为全集（筛选下拉需要列出所有出现过的模式/职业，与聚合口径无关）。
   */
  summary(filter?: MatchFilter, opts?: { includeArchived?: boolean }): MatchSummary {
    const includeArchived = !!opts?.includeArchived;
    // 记忆化（D-10）：同一筛选在记录不变时直接复用（返回值视为只读）。
    // 范围必须进缓存键，否则「含归档」与「只看活动集」会互相串味（D4）。
    const cacheKey = `${includeArchived ? 'all' : 'active'}|${filter ? JSON.stringify(filter) : ''}`;
    const cached = this.summaryCache.get(cacheKey);
    if (cached) return cached;
    const out = this.computeSummary(filter, includeArchived);
    if (this.summaryCache.size >= SUMMARY_CACHE_MAX) {
      this.summaryCache.delete(this.summaryCache.keys().next().value!);
    }
    this.summaryCache.set(cacheKey, out);
    return out;
  }

  /**
   * 卡组库 / 对阵图专用：按牌表指纹聚合活动集，不接受战绩页筛选。
   * 缓存键包含范围，禁止拿局部列表冒充完整统计（N02）。
   */
  /**
   * 一套卡组的战绩。
   *
   * @param deckName 卡组库里那套牌的名字。给了就按「同名 ∪ 同牌表」聚合：只按牌表指纹匹配
   *   意味着换一张牌统计就归零，而玩家心里那套牌是跨小改动连续的。名字为空（竞技场、
   *   未命名卡组）时退回纯牌表匹配，与本参数出现之前的行为一致。
   */
  deckStats(deckCode: string, deckName?: string): DeckStats {
    const code = String(deckCode ?? '').trim();
    const listKey = (code ? deckListFingerprintMemo(code) : undefined) ?? code;
    const name = String(deckName ?? '').trim();
    const cacheKey = `${listKey}|${name}|active|${MAX_RECORDS}`;
    const cached = this.deckStatsCache.get(cacheKey);
    if (cached) return cached;
    const byOpp = summaryDictionary<MatchSummaryBucket>();
    const bucket = summaryBucket();
    let byNameCount = 0;
    if (listKey || name) {
      for (const record of this.records) {
        const recKey = record.deckCode
          ? (deckListFingerprintMemo(record.deckCode) ?? record.deckCode)
          : '';
        const sameList = !!listKey && recKey === listKey;
        const sameName = !!name && (record.deckName ?? '').trim() === name;
        if (!sameList && !sameName) continue;
        if (!sameList) byNameCount++;
        addSummaryResult(bucket, record.result);
        const opp = record.oppClass || '_';
        addSummaryResult((byOpp[opp] ??= summaryBucket()), record.result);
      }
    }
    const out: DeckStats = {
      scope: 'active',
      activeLimit: MAX_RECORDS,
      listKey,
      w: bucket.w,
      l: bucket.l,
      tied: bucket.tied,
      total: bucket.total,
      rate: matchRateFromWl(bucket.w, bucket.l),
      byOpp,
      byNameCount,
    };
    if (this.deckStatsCache.size >= DECK_STATS_CACHE_MAX) {
      this.deckStatsCache.delete(this.deckStatsCache.keys().next().value!);
    }
    this.deckStatsCache.set(cacheKey, out);
    return out;
  }

  private computeSummary(filter?: MatchFilter, includeArchived = false): MatchSummary {
    const scope = this.recordsInScope(includeArchived);
    const out: MatchSummary = {
      ...summaryBucket(),
      byClass: summaryDictionary(),
      vsClass: summaryDictionary(),
      months: summaryDictionary(),
      byDeck: summaryDictionary(),
      byCoin: summaryDictionary(),
      byDuration: summaryDictionary(),
      byDeckList: summaryDictionary(),
      deckListKeys: summaryDictionary(),
      facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
      bg: {
        games: 0,
        placeN: 0,
        placeSum: 0,
        top4: 0,
        top1: 0,
        // R-18：名次墙（索引 0..7 = 第 1..8 名）与其余 bg 字段同口径（全量活动集经同一筛选），
        // 渲染层优先消费它，缺省才退回本地已加载的分页记录
        places: [0, 0, 0, 0, 0, 0, 0, 0],
        heroes: summaryDictionary(),
      },
    };
    const gameTypes = new Set<string>();
    const myClasses = new Set<string>();
    const formatTypes = new Set<string>();
    const monthKeys = new Set<string>();
    const oppClasses = new Set<string>();
    out.scope = includeArchived ? 'all' : 'active';
    for (const record of scope) {
      if (record.gameType) gameTypes.add(record.gameType);
      if (record.myClass) myClasses.add(record.myClass);
      if (record.oppClass) oppClasses.add(record.oppClass);
      if (record.formatType && record.formatType !== 'FT_UNKNOWN')
        formatTypes.add(record.formatType);
      monthKeys.add(matchMonthKey(record.ts));
      if (!matchesFilter(record, filter)) continue;
      addSummaryResult(out, record.result);
      out.firstTs = out.firstTs == null ? record.ts : Math.min(out.firstTs, record.ts);
      out.lastTs = out.lastTs == null ? record.ts : Math.max(out.lastTs, record.ts);
      const mine = record.myClass || '_';
      const opp = record.oppClass || '_';
      addSummaryResult((out.byClass[mine] ??= summaryBucket()), record.result);
      addSummaryResult((out.vsClass[opp] ??= summaryBucket()), record.result);
      // byDeck 与 byClass 同口径（筛选后）：筛"标准天梯"时卡组胜率不再混入战棋等其他模式
      if (record.deckCode) {
        addSummaryResult((out.byDeck[record.deckCode] ??= summaryBucket()), record.result);
        const listKey = deckListFingerprintMemo(record.deckCode) ?? record.deckCode;
        out.deckListKeys[record.deckCode] = listKey;
        addSummaryResult((out.byDeckList[listKey] ??= summaryBucket()), record.result);
      }
      const month = matchMonthKey(record.ts);
      addSummaryResult((out.months[month] ??= summaryBucket()), record.result);
      if (record.coinPlay === 'coin' || record.coinPlay === 'play') {
        addSummaryResult((out.byCoin[record.coinPlay] ??= summaryBucket()), record.result);
      }
      addSummaryResult(
        (out.byDuration[matchDurationBucket(record.durationSec)] ??= summaryBucket()),
        record.result,
      );
      if (!isBattlegroundsType(record.gameType)) continue;
      out.bg.games++;
      if (record.bgPlace != null) {
        out.bg.placeN++;
        out.bg.placeSum += record.bgPlace;
        if (record.bgPlace <= 4) out.bg.top4++;
        if (record.bgPlace === 1) out.bg.top1++;
        // 越界名次（脏数据）只进 placeN/placeSum，不污染 8 格名次墙
        if (record.bgPlace >= 1 && record.bgPlace <= 8) out.bg.places![record.bgPlace - 1]++;
      }
      if (record.bgHeroCardId) {
        const hero = (out.bg.heroes[record.bgHeroCardId] ??= {
          name: record.bgHeroName || record.bgHeroCardId,
          games: 0,
          placeN: 0,
          placeSum: 0,
          top4: 0,
          top1: 0,
        });
        hero.games++;
        if (record.bgPlace != null) {
          hero.placeN++;
          hero.placeSum += record.bgPlace;
          if (record.bgPlace <= 4) hero.top4++;
          if (record.bgPlace === 1) hero.top1++;
        }
      }
    }
    out.facets.gameTypes = [...gameTypes].sort();
    out.facets.myClasses = [...myClasses].sort();
    out.facets.formatTypes = [...formatTypes].sort();
    out.facets.months = [...monthKeys].sort();
    out.facets.oppClasses = [...oppClasses].sort();
    // 结果筛选只影响列表/汇总，不能删除中间败局后伪造连续胜负。
    const streakFilter: MatchFilter = {
      gameType: filter?.gameType,
      myClass: filter?.myClass,
      oppName: filter?.oppName,
      formatType: filter?.formatType,
      month: filter?.month,
      oppClass: filter?.oppClass,
      coinPlay: filter?.coinPlay,
      duration: filter?.duration,
    };
    const newest = scope
      .filter((record) => matchesFilter(record, streakFilter))
      .sort((a, b) => b.ts - a.ts);
    const streak = streakOfNewestFirst(newest);
    if (streak) out.streak = streak;
    return out;
  }

  append(rec: MatchRecord): void {
    const clean = sanitizeMatchRecord(rec);
    if (!clean) throw new Error('invalid match record');
    this.appendWal({ op: 'append', rec: clean });
    this.records.push(clean);
    this.bumpRevision();
    const compact = this.walOps >= MAX_WAL_OPS;
    // 超出上限：先归档再移除（归档失败则不裁剪）；快照仍按 WAL 阈值批量压缩。
    this.trimToCap();
    if (compact) this.compact();
  }

  /** 冷启动 catchup 可重复重放；带稳定 sourceKey 的记录只接受一次。 */
  appendUnique(rec: MatchRecord): boolean {
    let clean = sanitizeMatchRecord(rec);
    if (!clean) throw new Error('invalid match record');
    if (clean.sourceKey) {
      const rootSourceKey = clean.sourceKey;
      const familyPrefix = collisionFamilyPrefix(rootSourceKey);
      const familyIndices: number[] = [];
      for (let i = 0; i < this.records.length; i++) {
        const key = this.records[i].sourceKey;
        if (key === rootSourceKey || key?.startsWith(familyPrefix)) familyIndices.push(i);
      }
      const matchingIndices = familyIndices.filter((index) =>
        sameStableSourceMatch(this.records[index], clean!),
      );
      // 缺失字段是“未知”而不是通配授权；多个候选同时兼容时无法安全判断属于哪局，
      // 必须稳定分流，不能用 Array.find 固定污染第一条。
      const matchingIndex = matchingIndices.length === 1 ? matchingIndices[0] : undefined;
      if (matchingIndex !== undefined) {
        this.mergeReplayInto(matchingIndex, clean);
        return false;
      }
      if (familyIndices.length > 0) {
        // 极少数同名日志会话 + 同秒 CREATE_GAME 会撞基础键；按对局指纹稳定分流。
        clean = { ...clean, sourceKey: collisionSourceKey(clean, rootSourceKey) };
        const collisionIndex = this.records.findIndex(
          (item) => item.sourceKey === clean!.sourceKey,
        );
        if (collisionIndex >= 0) {
          this.mergeReplayInto(collisionIndex, clean);
          return false;
        }
      }
    }
    const legacyCandidates = clean.sourceKey
      ? this.records
          .map((item, index) => ({ item, index }))
          .filter(({ item }) => likelySameLegacyMatch(item, clean!))
          .map(({ index }) => index)
      : [];
    const legacy = legacyCandidates.length === 1 ? legacyCandidates[0] : -1;
    if (legacy >= 0 && this.records[legacy].note !== undefined && clean.note === undefined) {
      clean = { ...clean, note: this.records[legacy].note };
    }
    this.appendWal({ op: 'append', rec: clean });
    if (legacy >= 0) this.records[legacy] = clean;
    else this.records.push(clean);
    this.bumpRevision();
    const compact = this.walOps >= MAX_WAL_OPS;
    this.trimToCap();
    if (compact) this.compact();
    return true;
  }

  /**
   * 活动集超出 MAX_RECORDS 时：最旧的记录先追加进归档文件，成功后写 WAL trim 记录并移出内存；
   * 归档失败则本轮不裁剪、不覆盖，并向状态页透出。返回是否发生裁剪。
   */
  private trimToCap(): boolean {
    const overflow = this.records.length - MAX_RECORDS;
    if (overflow <= 0) return false;
    const evicted = this.records.slice(0, overflow);
    try {
      appendMatchArchive(this.archiveFile, evicted);
    } catch (error) {
      this.noteIssue({ kind: 'archive-failed', detail: errorMessage(error) });
      return false;
    }
    this.clearIssue('archive-failed');
    try {
      this.appendWal({ op: 'trim', keys: evicted.map(matchRecordKey) });
    } catch {
      // 归档已成功；trim 记录缺失只会让下次启动把同一批再归档一次（重复而非丢失）
    }
    this.records = this.records.slice(overflow);
    this.bumpRevision();
    return true;
  }

  /** 按稳定 sourceKey（旧记录回退 ts）定位并更新笔记；成功返回 true。 */
  setNote(key: string, note: string): boolean {
    const rec = this.records.find((record) => recordMatchesKey(record, key));
    if (!rec) return false;
    const clean = String(note).slice(0, 100_000);
    this.appendWal({ op: 'note', key: matchRecordKey(rec), note: clean });
    rec.note = clean;
    this.bumpRevision();
    if (this.walOps >= MAX_WAL_OPS) this.compact();
    return true;
  }

  /**
   * 只补写缺失的侧车分数（bgRating / rank）；已有值不覆盖。
   * WAL 口径与 setNote 相同：先追加再改内存，超阈值 compact。
   */
  patchMissingSidecar(
    key: string,
    patch: { bgRating?: number; rank?: MatchRecord['rank'] },
  ): boolean {
    const rec = this.records.find((record) => recordMatchesKey(record, key));
    if (!rec) return false;
    const nextBg =
      typeof patch.bgRating === 'number' && Number.isFinite(patch.bgRating)
        ? Math.max(0, Math.min(30_000, Math.floor(patch.bgRating)))
        : undefined;
    const nextRank = sanitizeMatchRank(patch.rank);
    const writeBg = nextBg != null && rec.bgRating == null;
    const writeRank = nextRank != null && rec.rank == null;
    if (!writeBg && !writeRank) return false;
    this.appendWal({
      op: 'sidecar',
      key: matchRecordKey(rec),
      ...(writeBg ? { bgRating: nextBg } : {}),
      ...(writeRank ? { rank: nextRank } : {}),
    });
    if (writeBg) rec.bgRating = nextBg;
    if (writeRank) rec.rank = nextRank;
    this.bumpRevision();
    if (this.walOps >= MAX_WAL_OPS) this.compact();
    return true;
  }

  /**
   * 重放命中已有记录：新字段覆盖旧字段，但保留原 sourceKey 与用户笔记；
   * 指纹无变化则不写 WAL（重复 catchup 不膨胀日志）。
   */
  private mergeReplayInto(index: number, clean: MatchRecord): void {
    const existing = this.records[index];
    const merged: MatchRecord = {
      ...existing,
      ...clean,
      sourceKey: existing.sourceKey,
      ...(existing.note !== undefined && clean.note === undefined ? { note: existing.note } : {}),
    };
    if (!sameMatchFingerprint(existing, merged)) {
      this.appendWal({ op: 'append', rec: merged });
      this.records[index] = merged;
      this.bumpRevision();
    }
  }

  private appendWal(op: MatchWalOp): void {
    fs.mkdirSync(path.dirname(this.walFile), { recursive: true });
    const fd = fs.openSync(this.walFile, 'a');
    try {
      // 每帧前置换行：若上次崩溃留下半行，本帧仍会成为独立可恢复 JSON 行。
      fs.writeFileSync(fd, `\n${JSON.stringify(op)}\n`, 'utf8');
      fs.fsyncSync(fd);
    } finally {
      fs.closeSync(fd);
    }
    this.walOps++;
  }

  private replayWal(): void {
    let text: string;
    try {
      text = fs.readFileSync(this.walFile, 'utf8');
    } catch (error) {
      // ENOENT = 首次使用，没有增量；EACCES / EIO / EISDIR 等必须拒压，否则不完整内存会清空 WAL。
      if (isNotFoundError(error)) return;
      this.snapshotLoadFailed = true;
      this.snapshotUnprotected = true;
      this.noteIssue({ kind: 'read-error', detail: `wal: ${errorMessage(error)}` });
      return;
    }
    const parsed: { line: string; op: MatchWalOp }[] = [];
    let invalidTail = false;
    for (const line of text.split(/\r?\n/)) {
      if (!line.trim()) continue;
      let op: unknown;
      try {
        op = JSON.parse(line) as unknown;
      } catch {
        // 进程在 append 中途退出时只会留下半行；忽略损坏尾部。
        invalidTail = true;
        continue;
      }
      if (!op || typeof op !== 'object' || Array.isArray(op) || !('op' in op)) {
        invalidTail = true;
        continue;
      }
      const candidate = op as Record<string, unknown>;
      if (candidate.op === 'append') {
        const clean = sanitizeMatchRecord(candidate.rec);
        if (!clean) {
          invalidTail = true;
          continue;
        }
        parsed.push({ line, op: { op: 'append', rec: clean } });
      } else if (candidate.op === 'note' && typeof candidate.note === 'string') {
        if (typeof candidate.key === 'string' && candidate.key) {
          parsed.push({
            line,
            op: { op: 'note', key: candidate.key, note: candidate.note.slice(0, 100_000) },
          });
        } else if (typeof candidate.ts === 'number' && Number.isFinite(candidate.ts)) {
          parsed.push({
            line,
            op: { op: 'note', ts: candidate.ts, note: candidate.note.slice(0, 100_000) },
          });
        } else {
          invalidTail = true;
        }
      } else if (candidate.op === 'sidecar' && typeof candidate.key === 'string' && candidate.key) {
        const bgRating =
          typeof candidate.bgRating === 'number' && Number.isFinite(candidate.bgRating)
            ? Math.max(0, Math.min(30_000, Math.floor(candidate.bgRating)))
            : undefined;
        const rank = sanitizeMatchRank(candidate.rank);
        if (bgRating == null && !rank) {
          invalidTail = true;
        } else {
          parsed.push({
            line,
            op: {
              op: 'sidecar',
              key: candidate.key,
              ...(bgRating != null ? { bgRating } : {}),
              ...(rank ? { rank } : {}),
            },
          });
        }
      } else if (
        candidate.op === 'trim' &&
        Array.isArray(candidate.keys) &&
        candidate.keys.every((key) => typeof key === 'string' && key.length > 0)
      ) {
        parsed.push({ line, op: { op: 'trim', keys: candidate.keys as string[] } });
      } else if (
        candidate.op === 'checkpoint' &&
        candidate.v === 2 &&
        typeof candidate.count === 'number' &&
        Number.isSafeInteger(candidate.count) &&
        candidate.count >= 0 &&
        typeof candidate.bytes === 'number' &&
        Number.isSafeInteger(candidate.bytes) &&
        candidate.bytes >= 0
      ) {
        parsed.push({
          line,
          op: { op: 'checkpoint', v: 2, count: candidate.count, bytes: candidate.bytes },
        });
      } else if (
        candidate.op === 'checkpoint' &&
        typeof candidate.snapshotHash === 'string' &&
        /^[a-f0-9]{64}$/.test(candidate.snapshotHash)
      ) {
        parsed.push({
          line,
          op: { op: 'checkpoint', snapshotHash: candidate.snapshotHash },
        });
      } else {
        invalidTail = true;
      }
    }
    // D6：v2 检查点只比「条数 + 磁盘快照字节数」；只有 WAL 里还留着旧版 v1 检查点时，
    // 才付一次全量 stableStringify + sha256 的代价（新写入的检查点一律是 v2）。
    const snapshotBytes = this.snapshotFileBytes();
    let legacyHash: string | undefined;
    let checkpointIndex = -1;
    for (let i = 0; i < parsed.length; i++) {
      const op = parsed[i].op;
      if (op.op !== 'checkpoint') continue;
      if ('v' in op) {
        if (op.count === this.records.length && op.bytes === snapshotBytes) checkpointIndex = i;
        continue;
      }
      legacyHash ??= recordsSnapshotHash(this.records);
      if (op.snapshotHash === legacyHash) checkpointIndex = i;
    }
    const active = parsed.slice(checkpointIndex + 1);
    for (const entry of active) {
      const op = entry.op;
      if (op.op === 'append') {
        const clean = op.rec;
        let existing = this.records.findIndex((r) =>
          clean.sourceKey && r.sourceKey
            ? r.sourceKey === clean.sourceKey
            : !clean.sourceKey && !r.sourceKey && sameMatchFingerprint(r, clean),
        );
        if (existing < 0 && clean.sourceKey) {
          const candidates = this.records
            .map((record, index) => ({ record, index }))
            .filter(({ record }) => likelySameLegacyMatch(record, clean))
            .map(({ index }) => index);
          if (candidates.length === 1) existing = candidates[0];
        }
        if (existing >= 0) this.records[existing] = clean;
        else this.records.push(clean);
      } else if (op.op === 'note') {
        const key = 'key' in op ? op.key : `ts:${op.ts}`;
        const rec = this.records.find((record) => recordMatchesKey(record, key));
        if (rec) rec.note = op.note;
      } else if (op.op === 'sidecar') {
        const rec = this.records.find((record) => recordMatchesKey(record, op.key));
        if (rec) {
          if (op.bgRating != null && rec.bgRating == null) rec.bgRating = op.bgRating;
          if (op.rank && rec.rank == null) rec.rank = op.rank;
        }
      } else if (op.op === 'trim') {
        // 这些记录已进归档；按键移除最旧的一条同键记录，不再重复归档
        for (const key of op.keys) {
          const index = this.records.findIndex((record) => matchRecordKey(record) === key);
          if (index >= 0) this.records.splice(index, 1);
        }
      }
      if (op.op !== 'checkpoint') this.walOps++;
    }
    if (invalidTail) {
      try {
        const validLines = active.map((entry) => entry.line);
        writeFileAtomic(this.walFile, validLines.length ? `${validLines.join('\n')}\n` : '');
      } catch {
        // 原 WAL 仍保留；本次已按合法前缀恢复，下一次启动可再次尝试修复。
      }
    }
    // 超出上限的部分由构造函数 trimToCap 归档后再移除，这里不截断。
  }

  /** 磁盘快照的字节数；读不到（首次启动 / 刚被改名让位）返回 -1，必定不匹配任何检查点 */
  private snapshotFileBytes(): number {
    try {
      return fs.statSync(this.file).size;
    } catch {
      return -1;
    }
  }

  private compact(): void {
    // 快照或 WAL 未能完整读入时只追加 WAL；绝不能用不完整内存覆盖磁盘历史或清空未重放的增量。
    // 下次启动读取恢复后会重放本次 WAL 并按正常阈值压缩。
    if (this.snapshotLoadFailed) return;
    // D6：只序列化一次，检查点直接记这份正文的条数与字节数，不再另做一遍
    // stableStringify + sha256（2000 条要多跑一遍 10–30 MB 的递归序列化与哈希）。
    const payload = JSON.stringify(this.records, null, 1);
    this.appendWal({
      op: 'checkpoint',
      v: 2,
      count: this.records.length,
      bytes: Buffer.byteLength(payload, 'utf8'),
    });
    writeFileAtomic(this.file, payload);
    fs.mkdirSync(path.dirname(this.walFile), { recursive: true });
    writeFileAtomic(this.walFile, '');
    this.walOps = 0;
  }
}
