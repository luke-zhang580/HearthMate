/**
 * 战棋血量曲线采样（trackerBg 用；从 arenaSeason.ts 挪出，B-26 / A-24）。
 * 同回合同数值不重复采样，且无变化时返回同一引用，便于上游按引用判断脏。
 */
export type BgHpPoint = { turn: number; mine: number; opp?: number };

export function snapshotBgHp(prev: BgHpPoint[], point: BgHpPoint, max = 16): BgHpPoint[] {
  const last = prev[prev.length - 1];
  if (last && last.turn === point.turn && last.mine === point.mine && last.opp === point.opp) {
    return prev;
  }
  const next = [...prev, point];
  return next.length > max ? next.slice(next.length - max) : next;
}
