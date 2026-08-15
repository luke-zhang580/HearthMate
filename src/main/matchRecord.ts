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
}): { gameType: string; myClass: string; result: string } {
  return {
    gameType: query.gameType,
    myClass: query.myClass,
    result: query.result,
  };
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

export function matchWlOf(
  recs: readonly { result: string }[],
): { w: number; l: number; tied: number; decided: number; total: number; rate: number } {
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
  return { w, l, tied, decided, total, rate: decided ? Math.round((w / decided) * 100) : 0 };
}
