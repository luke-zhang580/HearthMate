/**
 * 竞技场赛季摘要 / 高胜套 / 套评分：只汇总本地跑次，不编造社区套。
 */

export function arenaRunScoreAvg(
  picks: readonly { projectedDeckScore?: number; rankScore?: number }[] | undefined,
): number | undefined {
  if (!picks?.length) return undefined;
  let sum = 0;
  let n = 0;
  for (const p of picks) {
    const v = p.projectedDeckScore ?? p.rankScore;
    if (v == null || !Number.isFinite(v)) continue;
    sum += v;
    n++;
  }
  if (!n) return undefined;
  return Math.round((sum / n) * 10) / 10;
}

export interface ArenaSeasonRecap {
  games: number;
  wins: number;
  losses: number;
  avgWins?: number;
  avgScore?: number;
  highWins: number;
  /** 本窗口起点（补丁日或回退 30 天） */
  startTs: number;
}

export function arenaPatchDateMs(date: string | undefined, now: number): number | undefined {
  if (!date) return undefined;
  const t = Date.parse(date);
  if (!Number.isFinite(t) || t <= 0 || t > now) return undefined;
  return t;
}

export function arenaSeasonStartTs(now: number, patchDateMs?: number): number {
  if (
    patchDateMs != null &&
    Number.isFinite(patchDateMs) &&
    patchDateMs > 0 &&
    patchDateMs <= now
  ) {
    return patchDateMs;
  }
  return now - 30 * 24 * 60 * 60 * 1000;
}

export function arenaSeasonRecap<
  T extends { startTs: number; wins: number; losses: number; done?: boolean; score?: number },
>(runs: readonly T[], seasonStart: number): ArenaSeasonRecap {
  let games = 0;
  let wins = 0;
  let losses = 0;
  let winSum = 0;
  let done = 0;
  let scoreSum = 0;
  let scoreN = 0;
  let highWins = 0;
  // 单次遍历：已结束轮数与胜场和一起累计，不再二次 filter
  for (const run of runs) {
    if (run.startTs < seasonStart) continue;
    games++;
    wins += Math.max(0, run.wins);
    losses += Math.max(0, run.losses);
    if (run.done) {
      done++;
      winSum += Math.max(0, run.wins);
    }
    if (run.score != null && Number.isFinite(run.score)) {
      scoreSum += run.score;
      scoreN++;
    }
    if (run.wins >= 10) highWins++;
  }
  const out: ArenaSeasonRecap = { games, wins, losses, highWins, startTs: seasonStart };
  if (done > 0) out.avgWins = Math.round((winSum / done) * 10) / 10;
  if (scoreN > 0) out.avgScore = Math.round((scoreSum / scoreN) * 10) / 10;
  return out;
}

export function arenaHighWinRuns<T extends { wins: number }>(
  runs: readonly T[],
  minWins = 10,
): T[] {
  return runs.filter((r) => r.wins >= minWins);
}
