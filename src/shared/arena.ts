/** 竞技场选牌胜率色阶（主进程 arenaPickScore 与渲染层 overlayConstructed 共用）。 */

/** overlay 胜率色阶：≥56 高 / ≥45 中 / 其余低 */
export function arenaOfferWrTone(wr: number): 'wr-high' | 'wr-mid' | 'wr-low' {
  if (wr >= 56) return 'wr-high';
  if (wr >= 45) return 'wr-mid';
  return 'wr-low';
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
