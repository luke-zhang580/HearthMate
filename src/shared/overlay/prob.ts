/**
 * 抽牌概率（docs/12 §4.2 / §4.3：记牌器的核心价值之一，95c215e 整块删掉后 `.pct` 列空了）。
 *
 * 模型就是超几何分布，前提只有一条：**牌库里每张牌等概率**。
 * 洗牌后炉石的抽牌就是不放回抽样，所以「接下来 d 抽里至少摸到一张 X」
 *   = 1 − C(N−k, d) / C(N, d)
 *   = 1 − ∏_{i=0}^{d−1} (N−k−i) / (N−i)
 * 用连乘而不是组合数：N 最多 60 级，连乘不会溢出、也不用阶乘表。
 *
 * 不建模的东西（写在这儿免得下次有人以为是 bug）：
 *   · 「牌库顶 / 底」已知位置（Dredge、占卜）——那属于 L4，有了位置信息就不再是等概率；
 *   · 抽牌类随从的连锁抽牌、法术伤害之类的间接影响；
 *   · 对手侧只有 deckModelReliable 时才成立：有身份未知的离库牌时分母本身就是估的。
 */

/** 分母（牌库剩余张数）与分子（该牌剩余份数）都取整、夹到合法区间 */
function sane(copies: number, deckSize: number): { k: number; n: number } {
  const n = Number.isFinite(deckSize) ? Math.max(0, Math.floor(deckSize)) : 0;
  const k = Number.isFinite(copies) ? Math.min(n, Math.max(0, Math.floor(copies))) : 0;
  return { k, n };
}

/**
 * 下一抽正好抽到这张牌的概率（0–1）。
 * 牌库空、或这张牌已经不在牌库里 → 0（不是 NaN：0 份 / 0 张会上屏）。
 */
export function nextDrawChance(copies: number, deckSize: number): number {
  const { k, n } = sane(copies, deckSize);
  return n === 0 ? 0 : k / n;
}

/**
 * 接下来 `draws` 抽里**至少**抽到一张的概率（0–1）。
 * draws ≤ 0 → 0；draws ≥ 牌库张数 → 只要还有份数就是 1（整副都抽完了）。
 */
export function drawWithinChance(copies: number, deckSize: number, draws: number): number {
  const { k, n } = sane(copies, deckSize);
  const d = Number.isFinite(draws) ? Math.min(n, Math.max(0, Math.floor(draws))) : 0;
  if (k === 0 || n === 0 || d === 0) return 0;
  // 「一张都没摸到」= 每一抽都从剩下的非 X 牌里取
  let miss = 1;
  for (let i = 0; i < d; i++) {
    const left = n - k - i;
    if (left <= 0) return 1;
    miss *= left / (n - i);
  }
  return 1 - miss;
}

/** 概率 → 上屏文案：一位小数百分比（34px 的 pct 槽放得下「100.0%」） */
export function formatDrawPct(p: number): string {
  if (!Number.isFinite(p)) return '';
  const clamped = Math.min(1, Math.max(0, p));
  return `${(clamped * 100).toFixed(1)}%`;
}

/** 悬停提示给出的累计档位：下一抽之外再看 2 / 3 抽内 */
export const DRAW_WITHIN_STEPS: readonly number[] = [2, 3];

/**
 * 一行的概率组：下一抽 + 各累计档。
 * `copies <= 0`（已抽光 / 已离库）返回 null —— 那一格必须留空，
 * 显示「0.0%」会让人以为还有机会抽到。
 */
export function drawOddsFor(
  copies: number,
  deckSize: number,
  steps: readonly number[] = DRAW_WITHIN_STEPS,
): { next: number; within: { draws: number; chance: number }[] } | null {
  const { k, n } = sane(copies, deckSize);
  if (k === 0 || n === 0) return null;
  return {
    next: nextDrawChance(k, n),
    within: steps.map((draws) => ({ draws, chance: drawWithinChance(k, n, draws) })),
  };
}
