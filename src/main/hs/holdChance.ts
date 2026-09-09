import { atLeastOneDrawProb } from '../../shared/hypergeom.js';

export { atLeastOneDrawProb };

/**
 * 对手「至少一张在手」超几何概率。
 * 只在导入卡组、未污染、且 remaining 总和 = 物理牌库 + 未知来源手牌 时由调用方启用。
 * 生成牌未知槽、隐藏变形不得混入；本模块不做来源推断。
 */

/**
 * 未知手牌 h 张抽自 N 张未结算池、其中 K 张为目标时，至少一张在手的百分比（四舍五入 0–100）。
 * unknownHand > pool 是记账不一致（未知手牌比池还多），按「池已抽完」计 → 有目标即 100%；
 * 不能返回 0%——那是「绝对不在手」的断言，方向不安全（C-18）。
 */
export function atLeastOneHoldPercent(copies: number, pool: number, unknownHand: number): number {
  if (copies <= 0 || unknownHand <= 0 || pool <= 0) return 0;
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
