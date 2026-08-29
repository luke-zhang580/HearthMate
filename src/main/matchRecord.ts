/** 战绩列表上的纯汇总，无 electron / 存储依赖。 */

export function rematchHistoryFrom(
  matches: readonly { oppName?: string; result: string }[],
  oppName: string,
): { wins: number; losses: number } | undefined {
  let wins = 0;
  let losses = 0;
  for (const m of matches) {
    if (m.oppName !== oppName) continue;
    if (m.result === 'WON') wins++;
    else if (m.result === 'LOST') losses++;
  }
  return wins || losses ? { wins, losses } : undefined;
}

export function rematchCacheHit<T extends { name: string }>(
  cache: T | null | undefined,
  oppName: string,
): cache is T {
  return cache?.name === oppName;
}

export function withOptionalHistory<T extends object>(
  opp: T,
  history: { wins: number; losses: number } | undefined,
): T {
  return history ? { ...opp, history } : opp;
}

export function oppHasName(name: string | undefined | null): name is string {
  return !!name;
}

export function attachMatchRecordKeys<T>(
  visible: readonly T[],
  originals: readonly T[],
  keyOf: (record: T) => string,
): Array<T & { recordKey: string }> {
  return visible.map((record, index) => ({
    ...record,
    recordKey: keyOf(originals[index]),
  }));
}

export function matchPageFilterOf(query: {
  gameType: string;
  myClass: string;
  result: string;
  oppName?: string;
  formatType?: string;
  month?: string;
  oppClass?: string;
  note?: string;
  coinPlay?: string;
  duration?: string;
}): {
  gameType: string;
  myClass: string;
  result: string;
  oppName: string;
  formatType: string;
  month: string;
  oppClass: string;
  note: string;
  coinPlay: string;
  duration: string;
} {
  return {
    gameType: query.gameType,
    myClass: query.myClass,
    result: query.result,
    oppName: query.oppName ?? '',
    formatType: query.formatType ?? '',
    month: query.month ?? '',
    oppClass: query.oppClass ?? '',
    note: query.note ?? '',
    coinPlay: query.coinPlay ?? '',
    duration: query.duration ?? '',
  };
}

/** 对手名筛选：大小写不敏感子串；Foo 能打上 Foo#1234 */
export function matchOppNameHits(oppName: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (!oppName) return false;
  const full = oppName.toLowerCase();
  if (full.includes(q)) return true;
  const nick = full.split('#')[0] ?? '';
  return nick.includes(q);
}

export function matchPagePayload<T>(
  page: { total: number; records: T[] },
  visibleRecords: T[],
  keyOf: (record: T) => string,
): { total: number; records: Array<T & { recordKey: string }> } {
  return {
    total: page.total,
    records: attachMatchRecordKeys(visibleRecords, page.records, keyOf),
  };
}

/** 今日战绩：按本地日历日（now 所在日 00:00）过滤 */
export function todayRecordFrom(
  matches: readonly { ts: number; result: string }[],
  now = Date.now(),
): { w: number; l: number } {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const startTs = start.getTime();
  let w = 0;
  let l = 0;
  for (const m of matches) {
    if (m.ts < startTs) continue;
    if (m.result === 'WON') w++;
    else if (m.result === 'LOST') l++;
  }
  return { w, l };
}

/** ts → YYYY-MM（本地时区） */
export function matchMonthKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

/** 从最新记录往回数同结果（WON/LOST）次数；平局打断 */
export function matchStreakFrom(
  recs: readonly { ts: number; result: string }[],
): { result: 'WON' | 'LOST'; count: number } | undefined {
  const newest = [...recs].sort((a, b) => b.ts - a.ts);
  const first = newest[0]?.result;
  if (first !== 'WON' && first !== 'LOST') return undefined;
  let count = 0;
  for (const m of newest) {
    if (m.result !== first) break;
    count++;
  }
  return count ? { result: first, count } : undefined;
}

export function matchWlOf(recs: readonly { result: string }[]): {
  w: number;
  l: number;
  tied: number;
  decided: number;
  total: number;
  rate: number;
} {
  let w = 0;
  let l = 0;
  let tied = 0;
  for (const m of recs) {
    if (m.result === 'WON') w++;
    else if (m.result === 'LOST') l++;
    else if (m.result === 'TIED') tied++;
  }
  const total = recs.length;
  const decided = w + l;
  return { w, l, tied, decided, total, rate: matchRateFromWl(w, l) };
}

/** 已汇总 W/L 的胜率（与 matchWlOf.rate 同公式） */
export function matchRateFromWl(w: number, l: number): number {
  const decided = w + l;
  return decided ? Math.round((w / decided) * 100) : 0;
}

/** 筛选键：模式/职业/结果/对手名/格式/月份/对手职业/笔记/先后手/时长 */
export function matchFilterKeyOf(query: {
  gameType: string;
  myClass: string;
  result: string;
  oppName?: string;
  formatType?: string;
  month?: string;
  oppClass?: string;
  note?: string;
  coinPlay?: string;
  duration?: string;
}): string {
  return `${query.gameType}\0${query.myClass}\0${query.result}\0${query.oppName ?? ''}\0${query.formatType ?? ''}\0${query.month ?? ''}\0${query.oppClass ?? ''}\0${query.note ?? ''}\0${query.coinPlay ?? ''}\0${query.duration ?? ''}`;
}

/** 逐步回放：截止 step（含）的一侧出牌；step<0 表示全部 */
export function playsThroughStep<T extends { side: string }>(
  events: readonly T[],
  step: number,
  side: string,
): T[] {
  const slice = step < 0 ? events : events.slice(0, Math.max(0, step + 1));
  return slice.filter((ev) => ev.side === side);
}

export function countPlaysByCard(
  plays: readonly { cardId: string; name: string }[],
): { cardId: string; name: string; count: number }[] {
  const map = new Map<string, { cardId: string; name: string; count: number }>();
  for (const p of plays) {
    const cur = map.get(p.cardId);
    if (cur) cur.count++;
    else map.set(p.cardId, { cardId: p.cardId, name: p.name, count: 1 });
  }
  return [...map.values()];
}

/** 战绩时长桶：<5 分钟 / 5–15 分钟 / >15 分钟 */
export function matchDurationBucket(sec: number): 'short' | 'mid' | 'long' {
  if (sec < 300) return 'short';
  if (sec <= 900) return 'mid';
  return 'long';
}

export function matchNoteHits(note: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (note ?? '').toLowerCase().includes(q);
}

/** 段位曲线：传奇名次越小越好；非传奇用段位×10−星。缺样本返回 undefined。 */
export function matchRankScore(
  rank:
    | {
        league?: number;
        stars?: number;
        legend?: number;
      }
    | undefined,
): number | undefined {
  if (!rank) return undefined;
  if (rank.legend != null && rank.legend > 0) return 10_000 - rank.legend;
  if (rank.league == null || !Number.isFinite(rank.league)) return undefined;
  return rank.league * 10 - (rank.stars ?? 0);
}

/**
 * 主窗战绩行键（recordKey / source: / ts:）。
 * 不是 stats.matchRecordKey（source: / sha256 legacy:），不要合并。
 */
export function matchUiRecordKey(record: {
  recordKey?: string;
  sourceKey?: string;
  ts: number;
}): string {
  return record.recordKey ?? (record.sourceKey ? `source:${record.sourceKey}` : `ts:${record.ts}`);
}

/** 旧记录缺 format 或 FT_UNKNOWN 不占行 */
export function matchFormatKnown(formatType?: string): boolean {
  return !!formatType && formatType !== 'FT_UNKNOWN';
}

export function matchesEmptyKey(cacheLen: number): 'matches.empty' | 'matches.emptyFiltered' {
  return cacheLen ? 'matches.emptyFiltered' : 'matches.empty';
}

export function matchesMoreHidden(
  recsLen: number,
  displayLimit: number,
  cacheLen: number,
  total: number,
): boolean {
  return recsLen <= displayLimit && cacheLen >= total;
}

export function matchesCapVisible(
  recsLen: number,
  displayLimit: number,
  cacheLen: number,
  total: number,
): boolean {
  return recsLen > displayLimit || cacheLen < total;
}

export function matchRowHasNote(note?: string): boolean {
  return !!(note && note.trim());
}

/** 战绩展开行 colspan（时间/模式/职业/对手/结果/回合/时长） */
export const MATCH_COL_COUNT = 7;

/** 筛到非战棋模式或没有战棋局时隐藏总览 */
export function bgStatsShouldShow(bgGames: number, mode: string): boolean {
  return !!bgGames && (!mode || mode.startsWith('GT_BATTLEGROUNDS'));
}

export function bgAvgPlace(placeSum: number, n: number): number {
  return n ? placeSum / n : 0;
}

export function bgTop4Count(places: readonly (number | undefined | null)[]): number {
  return places.filter((p) => p != null && p <= 4).length;
}

export function bgTop1Count(places: readonly (number | undefined | null)[]): number {
  return places.filter((p) => p === 1).length;
}

export function pctOf(a: number, b: number): number {
  return b ? Math.round((a / b) * 100) : 0;
}
