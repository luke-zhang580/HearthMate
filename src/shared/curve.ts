/** 法力曲线 0–7+ 八档分桶（主进程 deckAnalysis 与渲染层 appArena 共用）。 */

/** 卡组分析 / 竞技场已选牌：0–6 各一桶，7+ 进索引 7；非法或负费按 0 */
export function manaCurveBucket(cost: number): number {
  const c = Number(cost);
  if (!Number.isFinite(c) || c < 0) return 0;
  return Math.min(7, Math.floor(c));
}

/** 已选牌费用汇总为 0–7+ 八档（与 analyzeDeck.curve 同桶） */
export function picksToCurve(picks: readonly { cost: number }[]): number[] {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const p of picks) curve[manaCurveBucket(p.cost)]++;
  return curve;
}
