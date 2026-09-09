/** 超几何「至少抽到一张」概率——主进程 holdChance 与渲染层 overlayMath 共用的唯一实现。 */

/**
 * 超几何：池剩 `pool` 张、目标剩 `copies` 张，抽 `draws` 张至少抽到 1 张的概率（0–1）。
 * `draws > pool` 时按抽完池计。overlay 抽牌%与持有%共用此口径。
 */
export function atLeastOneDrawProb(copies: number, pool: number, draws: number): number {
  // NaN 与 ±Infinity 不进乘法链（NaN <= 0 为 false 会一路算成 NaN）
  if (!Number.isFinite(copies) || !Number.isFinite(pool) || !Number.isFinite(draws)) return 0;
  if (copies <= 0 || draws <= 0 || pool <= 0) return 0;
  const k = draws > pool ? pool : draws;
  const r = copies > pool ? pool : copies;
  if (pool - r < k) return 1;
  let miss = 1;
  for (let i = 0; i < k; i++) miss *= (pool - r - i) / (pool - i);
  return 1 - miss;
}
