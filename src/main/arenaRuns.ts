/**
 * 竞技场轮次列表（get-arena-runs）与赛季摘要（hs.arenaSeason）的单一计算源（A-05 / A-30 / M-08）。
 *
 * - 顶层按 arenaRevision + matchesRevision + 卡库 / 云表身份记忆化，同一修订内多次读取零成本；
 * - 战绩先按轮次时间窗分组（双指针），不再每轮全扫战绩；
 * - 每轮评分按「输入指纹」缓存：一次 pick 只重算当前轮，不再对 ≤500 轮全量重评分；
 * - 读接口不再暗中写 ctx.arenaSeasonCache：buildState 与 IPC 都从这里取，竞技场页打开前就有值。
 */
import type { AppContext } from './mainContext';
import type { ArenaCardCloudStat } from './cloudStats';
import { arenaClassWinrate, topArenaCardsForClass } from './cloudStats';
import {
  arenaHeroCardClass,
  arenaOfferLookupFromCard,
  pickArenaStatBundle,
  type ArenaOfferCard,
} from './arenaPickScore';
import { scoreArenaRunPicks } from './arenaLive';
import { deckListFingerprint } from './deckstring';
import {
  arenaRunScoreAvg,
  arenaSeasonRecap,
  arenaSeasonStartTs,
  type ArenaSeasonRecap,
} from './arenaSeason';
import {
  arenaHeroDisplayName,
  arenaMatchesOf,
  arenaPickDisplayName,
  arenaRunListExtras,
  arenaRunRecordFromMatches,
  arenaRunRefCards,
  groupArenaMatchesByRun,
  sortArenaRunsChronologically,
  type ArenaMode,
  type ArenaRun,
} from './arenaStore';

export type ArenaRunListRow = ArenaRun & {
  heroName?: string;
  picks: ArenaOfferCard[];
  wins: number;
  losses: number;
  score?: number;
  statsMode?: ArenaMode;
  refCards?: ReturnType<typeof topArenaCardsForClass>;
};

export type ArenaRunScoreCacheEntry = { fp: string; picks: ArenaOfferCard[]; score?: number };
export type ArenaRunScoreCache = Map<string, ArenaRunScoreCacheEntry>;

export type ArenaRunsMemo = {
  key: string;
  rows: ArenaRunListRow[];
  seasonKey: string;
  season: ArenaSeasonRecap;
};

/** 计算所需的 ctx 子集（结构类型，测试可用假对象） */
export type ArenaRunsCtx = Pick<
  AppContext,
  | 'arenaStore'
  | 'matches'
  | 'cardsDb'
  | 'cloudArenaCards'
  | 'cloudArenaUgCards'
  | 'cloudArenaClassNormal'
  | 'cloudArenaClassUg'
  | 'cloudArenaClassOverviewNormal'
  | 'cloudArenaClassOverviewUg'
  | 'arenaPatchStartMs'
  | 'arenaRevision'
  | 'matchesRevision'
  | 'arenaRunsMemo'
  | 'arenaRunScoreCache'
>;

/** Map 对象身份令牌：云表被整体替换时令牌变化，原地 set 则靠 size / arenaRevision 兜底 */
const identityTokens = new WeakMap<object, number>();
let nextIdentityToken = 1;
function tokenOf(obj: object | null | undefined): number {
  if (!obj) return 0;
  let token = identityTokens.get(obj);
  if (!token) {
    token = nextIdentityToken++;
    identityTokens.set(obj, token);
  }
  return token;
}

function cardsDbToken(ctx: ArenaRunsCtx): string {
  return `${ctx.cardsDb.locale}:${ctx.cardsDb.count}:${ctx.cardsDb.status}`;
}

export function arenaRunsMemoKey(ctx: ArenaRunsCtx): string {
  return [
    ctx.arenaRevision,
    ctx.matchesRevision,
    cardsDbToken(ctx),
    tokenOf(ctx.cloudArenaCards),
    tokenOf(ctx.cloudArenaUgCards),
    `${tokenOf(ctx.cloudArenaClassNormal)}:${ctx.cloudArenaClassNormal.size}`,
    `${tokenOf(ctx.cloudArenaClassUg)}:${ctx.cloudArenaClassUg.size}`,
    tokenOf(ctx.cloudArenaClassOverviewNormal),
    tokenOf(ctx.cloudArenaClassOverviewUg),
  ].join('|');
}

function deckFp(deck: readonly { cardId: string; count: number }[] | undefined): string {
  return (deck ?? []).map((d) => `${d.cardId}x${d.count}`).join(',');
}

/** deckListFingerprint 记忆化（D3）：一次构建里同一套开局码只解一遍 */
const DECK_FP_CACHE_MAX = 256;
const deckFpCache = new Map<string, string | undefined>();

function deckListFingerprintMemo(code: string): string | undefined {
  if (deckFpCache.has(code)) return deckFpCache.get(code);
  const fp = deckListFingerprint(code);
  if (deckFpCache.size >= DECK_FP_CACHE_MAX) {
    deckFpCache.delete(deckFpCache.keys().next().value!);
  }
  deckFpCache.set(code, fp);
  return fp;
}

/** 全量构建行（不走顶层记忆化；每轮评分仍按指纹缓存） */
export function buildArenaRunRows(ctx: ArenaRunsCtx): ArenaRunListRow[] {
  const runs = sortArenaRunsChronologically(ctx.arenaStore.list());
  // D3：开局码指纹优先把对局钉到轮次，时间窗只当兜底——应用没开着时开的新一轮，
  // 以前会把整批对局记进上一轮。
  const grouped = groupArenaMatchesByRun(runs, arenaMatchesOf(ctx.matches.list()), {
    fingerprintOf: deckListFingerprintMemo,
  });
  const maps = {
    normal: { global: ctx.cloudArenaCards, byClass: ctx.cloudArenaClassNormal },
    underground: { global: ctx.cloudArenaUgCards, byClass: ctx.cloudArenaClassUg },
  };
  const cardsToken = cardsDbToken(ctx);
  const lookup = (id: string) => arenaOfferLookupFromCard(ctx.cardsDb.get(id));
  const live = new Set<string>();
  const rows = runs.map((run, i) => {
    live.add(run.id);
    const rec = arenaRunRecordFromMatches(run.mode, grouped[i] ?? []);
    const heroName = arenaHeroDisplayName(run.heroCardId, (id) => ctx.cardsDb.get(id));
    const heroClass = arenaHeroCardClass(run.heroCardId, (id) => ctx.cardsDb.get(id)?.cardClass);
    // 普通/地下口径不可互相回退；模式未知时（含已结束 run，A-07）允许用「先有数据的表」，
    // statsMode 如实标注来源，不再让整轮无评分。已标明普通/地下则绝不交叉回退。
    const scored = pickArenaStatBundle({
      runMode: rec.observedMode,
      heroClass,
      maps,
      fallbackWhenUnknown: true,
    });
    const globalStats: Map<string, ArenaCardCloudStat> | null | undefined =
      scored.statsContext && scored.statsContext !== 'global'
        ? scored.statsMode === 'underground'
          ? ctx.cloudArenaUgCards
          : ctx.cloudArenaCards
        : undefined;
    const classWinrate = arenaClassWinrate(
      scored.statsMode === 'underground'
        ? ctx.cloudArenaClassOverviewUg
        : ctx.cloudArenaClassOverviewNormal,
      heroClass,
    );
    const fp = [
      run.picks.map((p) => p.cardId).join(','),
      deckFp(run.deck),
      run.heroCardId ?? '',
      scored.statsMode ?? '',
      scored.statsContext ?? '',
      tokenOf(scored.map),
      tokenOf(globalStats),
      classWinrate ?? '',
      cardsToken,
    ].join('|');
    let entry = ctx.arenaRunScoreCache.get(run.id);
    if (!entry || entry.fp !== fp) {
      // 有权威牌集快照时优先展示；每抓相对「选它当时已有的牌」打分（不是事后全套）。
      const namedPicks = run.picks.map((p) => ({
        cardId: p.cardId,
        name: arenaPickDisplayName(p.name, ctx.cardsDb.get(p.cardId)?.name, p.cardId),
      }));
      const picks = scoreArenaRunPicks({
        picks: namedPicks,
        deck: run.deck,
        stats: scored.map,
        globalStats,
        classWinrate,
        lookup,
        rootOf: (id) => ctx.cardsDb.getRootCardId(id),
        relatedIdsOf: (id) => ctx.cardsDb.firestoneRelatedIds(id),
      });
      entry = { fp, picks, score: arenaRunScoreAvg(picks) };
      ctx.arenaRunScoreCache.set(run.id, entry);
    }
    // 参考榜只给进行中；云端 Map 缺失则不带 refCards（前端空态）
    const listMap = run.done ? null : scored.map;
    const refCards = arenaRunRefCards(run.done, listMap, heroClass, (map, klass) =>
      topArenaCardsForClass(map, (id) => ctx.cardsDb.get(id), klass),
    );
    return {
      ...run,
      heroName,
      picks: entry.picks,
      wins: rec.wins,
      losses: rec.losses,
      ...(entry.score != null ? { score: entry.score } : {}),
      ...arenaRunListExtras({
        cloudMap: listMap,
        observedMode: rec.observedMode,
        refCards,
        offer: undefined,
      }),
    };
  });
  for (const id of [...ctx.arenaRunScoreCache.keys()]) {
    if (!live.has(id)) ctx.arenaRunScoreCache.delete(id);
  }
  return rows;
}

/** 无补丁日时的 30 天回退窗口按小时对齐，避免 startTs 每帧变化引发整份 state 重发 */
export function arenaSeasonClock(now: number): number {
  return Math.floor(now / 3_600_000) * 3_600_000;
}

/**
 * 记忆化入口：行按修订键缓存；赛季摘要按（行键 + 窗口起点）缓存。
 * 结果对象在键不变时保持同一引用（buildState 去重友好）。
 */
export function arenaRunsView(
  ctx: ArenaRunsCtx,
  now = Date.now(),
): { rows: ArenaRunListRow[]; season: ArenaSeasonRecap } {
  const key = arenaRunsMemoKey(ctx);
  const seasonStart = arenaSeasonStartTs(arenaSeasonClock(now), ctx.arenaPatchStartMs);
  const seasonKey = `${key}|${seasonStart}`;
  let memo = ctx.arenaRunsMemo;
  if (!memo || memo.key !== key) {
    const rows = buildArenaRunRows(ctx);
    memo = { key, rows, seasonKey, season: arenaSeasonRecap(rows, seasonStart) };
    ctx.arenaRunsMemo = memo;
  } else if (memo.seasonKey !== seasonKey) {
    memo.seasonKey = seasonKey;
    memo.season = arenaSeasonRecap(memo.rows, seasonStart);
  }
  return { rows: memo.rows, season: memo.season };
}
