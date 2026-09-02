import { readJsonArraySafe, writeFileAtomic, writeJsonAtomic } from './fsSafe';
import type { MatchRecord } from './types';
import {
  matchStreakFrom,
  matchMonthKey,
  matchOppNameHits,
  matchNoteHits,
  matchDurationBucket,
} from './matchRecord';
import { parseBgBoardExport } from './bgBoardIo';
import { deckListFingerprint } from './deckstring';
import { isBattlegroundsType } from './hs/powerLog';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { createHash } from 'node:crypto';

const MAX_RECORDS = 5000;
const MAX_WAL_OPS = 100;
type MatchWalOp =
  | { op: 'append'; rec: MatchRecord }
  | { op: 'note'; key: string; note: string }
  | { op: 'note'; ts: number; note: string }
  | { op: 'sidecar'; key: string; bgRating?: number; rank?: NonNullable<MatchRecord['rank']> }
  | { op: 'checkpoint'; snapshotHash: string };

/** 启动 catchup 时侧车尚未就绪；只补最近结束、且缺分数的对局 */
export const SIDECAR_ENRICH_MAX_AGE_MS = 10 * 60 * 1000;
export const SIDECAR_ENRICH_PENDING_CAP = 20;

export type SidecarEnrichKind = 'bg' | 'ladder';

export type PendingSidecarEnrichment = {
  key: string;
  kind: SidecarEnrichKind;
  formatType?: string;
};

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

function recordsSnapshotHash(records: readonly MatchRecord[]): string {
  return createHash('sha256').update(JSON.stringify(records), 'utf8').digest('hex');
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
] as const;

/** CSV 字段转义：含逗号/引号/换行时用双引号包裹，引号翻倍 */
function csvEscape(v: string): string {
  // 电子表格会把 = + - @ 前缀（含前置空白/控制符）当公式；前置单引号强制按文本解释。
  const formula = /^[\u0000-\u0020]*[=+\-@]/.test(v);
  const safe = formula ? `'${v}` : v;
  if (formula || /[",\r\n]/.test(safe)) return `"${safe.replace(/"/g, '""')}"`;
  return safe;
}

/** 将战绩导出为 UTF-8 CSV（带 BOM），便于 Excel 打开 */
export function matchesToCsv(records: MatchRecord[]): string {
  const lines: string[] = [CSV_HEADERS.join(',')];
  for (const m of records) {
    const row = [
      new Date(m.ts).toISOString(),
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
    ].map((c) => csvEscape(String(c)));
    lines.push(row.join(','));
  }
  return `\ufeff${lines.join('\n')}\n`;
}

export interface MatchSummaryBucket {
  w: number;
  l: number;
  tied: number;
  total: number;
}

export interface MatchSummary extends MatchSummaryBucket {
  byClass: Record<string, MatchSummaryBucket>;
  vsClass: Record<string, MatchSummaryBucket>;
  months: Record<string, MatchSummaryBucket>;
  byDeck: Record<string, MatchSummaryBucket>;
  /** 先后手（只计写入了 coinPlay 的记录） */
  byCoin: Record<string, MatchSummaryBucket>;
  /** 时长桶 short / mid / long */
  byDuration: Record<string, MatchSummaryBucket>;
  /** 同牌表合并（卡组码文本不同仍算一套） */
  byDeckList: Record<string, MatchSummaryBucket>;
  /** deckCode → 牌表指纹；渲染层用它把多版本码合并到 byDeckList */
  deckListKeys: Record<string, string>;
  facets: {
    gameTypes: string[];
    myClasses: string[];
    formatTypes: string[];
    months: string[];
    oppClasses: string[];
  };
  firstTs?: number;
  lastTs?: number;
  streak?: { result: 'WON' | 'LOST'; count: number };
  bg: {
    games: number;
    placeN: number;
    placeSum: number;
    top4: number;
    top1: number;
    heroes: Record<
      string,
      { name: string; games: number; placeN: number; placeSum: number; top4: number; top1: number }
    >;
  };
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

function matchesFilter(record: MatchRecord, filter?: MatchFilter): boolean {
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

export class MatchStore {
  private records: MatchRecord[] = [];
  private walFile: string;
  private walOps = 0;
  private snapshotLoadFailed = false;

  constructor(private file: string) {
    // 根不是数组（{} / null / 半截 JSON）时回退空数组并备份坏文件，避免后续 push/find 崩溃
    this.records = readJsonArraySafe<unknown>(file, [], () => {
      this.snapshotLoadFailed = true;
    })
      .map(sanitizeMatchRecord)
      .filter((rec): rec is MatchRecord => !!rec)
      .slice(-MAX_RECORDS);
    this.walFile = `${file}.wal`;
    this.replayWal();
  }

  list(): MatchRecord[] {
    return this.records;
  }

  /** 清空全部对局记录（含 WAL）；写盘失败抛错且内存不变。返回删除条数。 */
  clearAll(): number {
    const n = this.records.length;
    writeJsonAtomic(this.file, [], 1);
    writeFileAtomic(this.walFile, '');
    this.records = [];
    this.snapshotLoadFailed = false;
    this.walOps = 0;
    return n;
  }

  /** 从最新记录向前分页；records 保持时间升序，便于客户端前置拼接。 */
  page(offset = 0, limit = 500, filter?: MatchFilter): { records: MatchRecord[]; total: number } {
    const safeOffset = Math.max(0, Math.floor(Number(offset) || 0));
    const rawLimit = Number(limit);
    const safeLimit = Math.max(
      1,
      Math.min(1000, Number.isFinite(rawLimit) ? Math.floor(rawLimit) : 500),
    );
    const records = filter
      ? this.records.filter((record) => matchesFilter(record, filter))
      : this.records;
    const end = Math.max(0, records.length - safeOffset);
    const start = Math.max(0, end - safeLimit);
    return { records: records.slice(start, end), total: records.length };
  }

  /**
   * 汇总统计。byClass/vsClass/months/byDeck 均只统计筛选后的记录（同一口径）；
   * facets 刻意为全集（筛选下拉需要列出所有出现过的模式/职业，与聚合口径无关）。
   */
  summary(filter?: MatchFilter): MatchSummary {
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
        heroes: summaryDictionary(),
      },
    };
    const gameTypes = new Set<string>();
    const myClasses = new Set<string>();
    const formatTypes = new Set<string>();
    const monthKeys = new Set<string>();
    const oppClasses = new Set<string>();
    for (const record of this.records) {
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
        const listKey = deckListFingerprint(record.deckCode) ?? record.deckCode;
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
    const newest = this.records
      .filter((record) => matchesFilter(record, streakFilter))
      .sort((a, b) => b.ts - a.ts);
    const streak = matchStreakFrom(newest);
    if (streak) out.streak = streak;
    return out;
  }

  append(rec: MatchRecord): void {
    const clean = sanitizeMatchRecord(rec);
    if (!clean) throw new Error('invalid match record');
    this.appendWal({ op: 'append', rec: clean });
    this.records.push(clean);
    const compact = this.walOps >= MAX_WAL_OPS;
    if (this.records.length > MAX_RECORDS) {
      this.records = this.records.slice(-MAX_RECORDS);
      // WAL replay 后同样会裁到 MAX_RECORDS；按正常 WAL 阈值批量 compact。
    }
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
        const existing = this.records[matchingIndex];
        const merged: MatchRecord = {
          ...existing,
          ...clean,
          sourceKey: existing.sourceKey,
          ...(existing.note !== undefined && clean.note === undefined
            ? { note: existing.note }
            : {}),
        };
        if (!sameMatchFingerprint(existing, merged)) {
          this.appendWal({ op: 'append', rec: merged });
          this.records[matchingIndex] = merged;
        }
        return false;
      }
      if (familyIndices.length > 0) {
        // 极少数同名日志会话 + 同秒 CREATE_GAME 会撞基础键；按对局指纹稳定分流。
        clean = { ...clean, sourceKey: collisionSourceKey(clean, rootSourceKey) };
        const collisionIndex = this.records.findIndex(
          (item) => item.sourceKey === clean!.sourceKey,
        );
        if (collisionIndex >= 0) {
          const existing = this.records[collisionIndex];
          const merged: MatchRecord = {
            ...existing,
            ...clean,
            sourceKey: existing.sourceKey,
            ...(existing.note !== undefined && clean.note === undefined
              ? { note: existing.note }
              : {}),
          };
          if (!sameMatchFingerprint(existing, merged)) {
            this.appendWal({ op: 'append', rec: merged });
            this.records[collisionIndex] = merged;
          }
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
    const compact = this.walOps >= MAX_WAL_OPS;
    if (this.records.length > MAX_RECORDS) {
      this.records = this.records.slice(-MAX_RECORDS);
      // WAL replay 后同样会裁到 MAX_RECORDS；无需每新增一局都同步重写 5000 条快照。
    }
    if (compact) this.compact();
    return true;
  }

  /** 按稳定 sourceKey（旧记录回退 ts）定位并更新笔记；成功返回 true。 */
  setNote(key: string, note: string): boolean {
    const rec = this.records.find((record) => recordMatchesKey(record, key));
    if (!rec) return false;
    const clean = String(note).slice(0, 100_000);
    this.appendWal({ op: 'note', key: matchRecordKey(rec), note: clean });
    rec.note = clean;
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
    if (this.walOps >= MAX_WAL_OPS) this.compact();
    return true;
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
    let text = '';
    try {
      text = fs.readFileSync(this.walFile, 'utf8');
    } catch {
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
    const loadedHash = recordsSnapshotHash(this.records);
    let checkpointIndex = -1;
    for (let i = 0; i < parsed.length; i++) {
      const op = parsed[i].op;
      if (op.op === 'checkpoint' && op.snapshotHash === loadedHash) checkpointIndex = i;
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
    if (this.records.length > MAX_RECORDS) this.records = this.records.slice(-MAX_RECORDS);
  }

  private compact(): void {
    // 本次启动未能读取合法快照时只追加 WAL；绝不能用不完整内存覆盖磁盘历史。
    // 下次启动读取恢复后会重放本次 WAL 并按正常阈值压缩。
    if (this.snapshotLoadFailed) return;
    const snapshotHash = recordsSnapshotHash(this.records);
    this.appendWal({ op: 'checkpoint', snapshotHash });
    writeJsonAtomic(this.file, this.records, 1);
    fs.mkdirSync(path.dirname(this.walFile), { recursive: true });
    writeFileAtomic(this.walFile, '');
    this.walOps = 0;
  }
}
