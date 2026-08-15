/**
 * 对手「至少一张在手」超几何概率。
 * 只在导入卡组、未污染、且 remaining 总和 = 物理牌库 + 未知来源手牌 时由调用方启用。
 * 生成牌未知槽、隐藏变形不得混入；本模块不做来源推断。
 */

/**
 * 超几何：池剩 `pool` 张、目标剩 `copies` 张，抽 `draws` 张至少抽到 1 张的概率（0–1）。
 * `draws > pool` 时按抽完池计。overlay 抽牌%与持有%共用此口径。
 */
export function atLeastOneDrawProb(copies: number, pool: number, draws: number): number {
  if (copies <= 0 || draws <= 0 || pool <= 0) return 0;
  const k = draws > pool ? pool : draws;
  const r = copies > pool ? pool : copies;
  if (pool - r < k) return 1;
  let miss = 1;
  for (let i = 0; i < k; i++) miss *= (pool - r - i) / (pool - i);
  return 1 - miss;
}

/** 未知手牌 h 张抽自 N 张未结算池、其中 K 张为目标时，至少一张在手的百分比（四舍五入 0–100）。 */
export function atLeastOneHoldPercent(copies: number, pool: number, unknownHand: number): number {
  if (copies <= 0 || unknownHand <= 0 || pool <= 0 || unknownHand > pool) return 0;
  return Math.min(100, Math.round(atLeastOneDrawProb(copies, pool, unknownHand) * 100));
}

/**
 * 单卡持有概率。已知在手 → 100；无未知来源手牌则不猜（undefined，避免把「全在牌库」写成 0% 噪音）。
 */
export function holdChanceForCard(opts: {
  remaining: number;
  pool: number;
  unknownHand: number;
  knownInHand: boolean;
}): number | undefined {
  if (opts.knownInHand) return 100;
  if (opts.unknownHand <= 0 || opts.remaining <= 0 || opts.pool <= 0) return undefined;
  return atLeastOneHoldPercent(opts.remaining, opts.pool, opts.unknownHand);
}

/** overlay 累计抽到：2 张内 / 3 张内百分比；池或副本无效则不下发 */
export function drawCumPercents(
  copies: number,
  pool: number,
): { p2: number; p3: number } | undefined {
  if (copies <= 0 || pool <= 0) return undefined;
  return {
    p2: Math.round(atLeastOneDrawProb(copies, pool, 2) * 100),
    p3: Math.round(atLeastOneDrawProb(copies, pool, 3) * 100),
  };
}
