/**
 * 酒馆战棋视图纯函数（docs/12 WP-D 新增）。
 * 只放无副作用、主进程与渲染层都可能用到的计算；有状态的部分留在 trackerBg / overlayBg。
 * 刻意不并进 src/shared/overlay.ts——那个文件正在被 WP-G 拆分。
 */

/**
 * 本局可用部落下，该随从是否还会出现在酒馆。
 *
 * - `available` 为空 = 本局部落未知（日志 BACON_SUBSET_* 尚未到达）：不过滤，
 *   宁可多列也不要在部落信息缺失时凭空把半个池子藏起来。
 * - 无种族 / 含 `ALL` 的随从（中立与全部落牌）不受轮换影响，恒保留。
 */
export function bgMinionInAvailableRaces(
  races: readonly string[] | undefined,
  available: ReadonlySet<string>,
): boolean {
  if (available.size === 0) return true;
  if (!races || races.length === 0) return true;
  for (const race of races) {
    if (race === 'ALL') return true;
    if (available.has(race)) return true;
  }
  return false;
}

/**
 * 「余 n」是否可信。
 *
 * 每酒馆等级的池份数表（BG_POOL_COPIES_BY_TIER）是**单人模式**口径；
 * Duos 另有一套份数，用单人表去减会给出一个看着精确、实际系统性偏小的数字。
 * 不可信时应当隐藏数字并说明原因，而不是照样显示。
 */
export type BgPoolRemainingDoubt = 'duo';

export function bgPoolRemainingDoubt(isDuo: boolean): BgPoolRemainingDoubt | undefined {
  return isDuo ? 'duo' : undefined;
}
