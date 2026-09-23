/** 竞技场选牌胜率色阶（主进程 arenaPickScore 与渲染层 overlayConstructed 共用）。 */

/** overlay 胜率色阶：≥56 高 / ≥45 中 / 其余低 */
export function arenaOfferWrTone(wr: number): 'wr-high' | 'wr-mid' | 'wr-low' {
  if (wr >= 56) return 'wr-high';
  if (wr >= 45) return 'wr-mid';
  return 'wr-low';
}

/**
 * Arena.log `SetDraftMode` 是否允许三选一评分 / 选秀态（与 Rust `arena_offer_ui_drafting` 同口径）：
 * `DRAFTING` 与地下竞技场输后重抽的 `REDRAFTING`（B3-12）；mode 未知时不禁（等日志或侧车候选）。
 * `ACTIVE_DRAFT_DECK`（做好准备）/ `IN_REWARDS` / `NO_ACTIVE_DRAFT` 一律不是选秀态。
 */
export function arenaDraftModeAllowsOffer(mode: string | null | undefined): boolean {
  return !mode || mode === 'DRAFTING' || mode === 'REDRAFTING';
}

/** Firestone 职业分表文件名（全小写）；与 cardClass 的映射见 arenaPickScore.arenaClassContext。 */
export const ARENA_CLASS_CONTEXTS = [
  'deathknight',
  'demonhunter',
  'druid',
  'hunter',
  'mage',
  'paladin',
  'priest',
  'rogue',
  'shaman',
  'warlock',
  'warrior',
] as const;

/** 竞技场云统计上下文：global 全职业表或 Firestone 职业分表。 */
export type ArenaStatContext = 'global' | (typeof ARENA_CLASS_CONTEXTS)[number];

/**
 * 竞技场页主列表口径：与 arenaSeason.arenaSeasonRecap / 高胜列表同一窗口——
 * 只取赛季起点之后的跑次。此前摘要按本补丁算、列表却铺全量，上个补丁的轮次会一直挂着。
 * seasonStart 为 0（无赛季信息）时退化为全部。
 */
export function arenaRunsInSeason<T extends { startTs: number }>(
  runs: readonly T[],
  seasonStart: number,
): T[] {
  if (!(seasonStart > 0)) return [...runs];
  return runs.filter((r) => r.startTs >= seasonStart);
}

/**
 * 「高胜场次」列表口径（R-27）：与 arenaSeason.arenaSeasonRecap 的 highWins 同一窗口——
 * 只取赛季起点之后的跑次。此前列表取全量 arenaCache 而摘要只算本赛季，两处数字对不上。
 * seasonStart 为 0（无赛季信息）时退化为全部。
 */
export function arenaSeasonHighWinRuns<T extends { wins: number; startTs: number }>(
  runs: readonly T[],
  seasonStart: number,
  minWins = 10,
): T[] {
  return arenaRunsInSeason(runs, seasonStart).filter((r) => r.wins >= minWins);
}
