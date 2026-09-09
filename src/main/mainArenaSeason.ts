/**
 * `hs.arenaSeason` 的主进程侧计算（M-08）：不再依赖 get-arena-runs 的写副作用，
 * buildState 按 arenaRevision + 补丁日 + 日历日记忆化调用 computeArenaSeason。
 *
 * 口径与 get-arena-runs 一致（同一批纯函数）：W/L 来自轮次时间窗内的竞技场战绩，
 * 评分只对赛季窗口内的轮次算（窗口外的轮次不参与摘要，也就不必为它们跑评分）。
 */
import { scoreArenaRunPicks } from './arenaLive';
import {
  arenaHeroCardClass,
  arenaOfferLookupFromCard,
  pickArenaStatBundle,
} from './arenaPickScore';
import { arenaRunScoreAvg, arenaSeasonRecap, arenaSeasonStartTs } from './arenaSeason';
import type { ArenaSeasonRecap } from './arenaSeason';
import {
  arenaMatchesOf,
  arenaPickDisplayName,
  arenaRunNextStartTs,
  arenaRunWindowRecord,
  sortArenaRunsChronologically,
  type ArenaRun,
} from './arenaStore';
import type { CardsDb } from './cards';
import type { ArenaCardCloudStat, ArenaClassCloudStat } from './cloudStats';
import { arenaClassWinrate } from './cloudStats';
import type { ArenaStatBundle } from './arenaPickScore';

export interface ArenaSeasonDeps {
  runs: readonly ArenaRun[];
  matches: readonly { ts: number; gameType?: string; result: string }[];
  now: number;
  patchStartMs: number | undefined;
  cardsDb: Pick<CardsDb, 'get' | 'getRootCardId' | 'firestoneRelatedIds'>;
  arenaStatMaps(): {
    normal: ArenaStatBundle<ArenaCardCloudStat>;
    underground: ArenaStatBundle<ArenaCardCloudStat>;
  };
  cloudArenaCards: Map<string, ArenaCardCloudStat> | null;
  cloudArenaUgCards: Map<string, ArenaCardCloudStat> | null;
  classOverviewNormal: Map<string, ArenaClassCloudStat> | null;
  classOverviewUg: Map<string, ArenaClassCloudStat> | null;
}

/** 无任何轮次时不下发摘要（与旧行为一致：打开过竞技场页前 arenaSeason 为空） */
export function computeArenaSeason(deps: ArenaSeasonDeps): ArenaSeasonRecap | undefined {
  if (!deps.runs.length) return undefined;
  const seasonStart = arenaSeasonStartTs(deps.now, deps.patchStartMs);
  const runs = sortArenaRunsChronologically(deps.runs);
  const arenaMatches = arenaMatchesOf(deps.matches);
  const rows: { startTs: number; wins: number; losses: number; done?: boolean; score?: number }[] =
    [];
  for (let i = 0; i < runs.length; i++) {
    const run = runs[i]!;
    if (run.startTs < seasonStart) continue;
    const { wins, losses, observedMode } = arenaRunWindowRecord(
      run.startTs,
      arenaRunNextStartTs(runs[i + 1]),
      run.mode,
      arenaMatches,
    );
    const heroClass = arenaHeroCardClass(run.heroCardId, (id) => deps.cardsDb.get(id)?.cardClass);
    const scored = pickArenaStatBundle({
      runMode: observedMode,
      heroClass,
      maps: deps.arenaStatMaps(),
      fallbackWhenUnknown: !run.done,
    });
    let score: number | undefined;
    if (run.picks.length) {
      const picks = scoreArenaRunPicks({
        picks: run.picks.map((p) => ({
          cardId: p.cardId,
          name: arenaPickDisplayName(p.name, deps.cardsDb.get(p.cardId)?.name, p.cardId),
        })),
        deck: run.deck,
        stats: scored.map,
        globalStats:
          scored.statsContext && scored.statsContext !== 'global'
            ? scored.statsMode === 'underground'
              ? deps.cloudArenaUgCards
              : deps.cloudArenaCards
            : undefined,
        classWinrate: arenaClassWinrate(
          scored.statsMode === 'underground' ? deps.classOverviewUg : deps.classOverviewNormal,
          heroClass,
        ),
        lookup: (id) => arenaOfferLookupFromCard(deps.cardsDb.get(id)),
        rootOf: (id) => deps.cardsDb.getRootCardId(id),
        relatedIdsOf: (id) => deps.cardsDb.firestoneRelatedIds(id),
      });
      score = arenaRunScoreAvg(picks);
    }
    rows.push({
      startTs: run.startTs,
      wins,
      losses,
      done: run.done,
      ...(score != null ? { score } : {}),
    });
  }
  return arenaSeasonRecap(rows, seasonStart);
}
