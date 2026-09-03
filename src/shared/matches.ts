/** 战绩列表/明细的纯函数（主进程 matchRecord/stats 与渲染层 appMatches 共用）。 */

/** 对手名筛选：大小写不敏感子串；Foo 能打上 Foo#1234 */
export function matchOppNameHits(oppName: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (!oppName) return false;
  const full = oppName.toLowerCase();
  if (full.includes(q)) return true;
  const nick = full.split('#')[0] ?? '';
  return nick.includes(q);
}

/** 逐步回放：截止 step（含）的一侧出牌；step<0 表示全部 */
export function playsThroughStep<T extends { side: string }>(
  events: readonly T[],
  step: number,
  side: string,
): T[] {
  const slice = step < 0 ? events : events.slice(0, Math.max(0, step + 1));
  return slice.filter((ev) => ev.side === side);
}

export function countPlaysByCard(
  plays: readonly { cardId: string; name: string }[],
): { cardId: string; name: string; count: number }[] {
  const map = new Map<string, { cardId: string; name: string; count: number }>();
  for (const p of plays) {
    const cur = map.get(p.cardId);
    if (cur) cur.count++;
    else map.set(p.cardId, { cardId: p.cardId, name: p.name, count: 1 });
  }
  return [...map.values()];
}

/** 段位曲线：传奇名次越小越好；非传奇用段位×10−星。缺样本返回 undefined。 */
export function matchRankScore(
  rank:
    | {
        league?: number;
        stars?: number;
        legend?: number;
      }
    | undefined,
): number | undefined {
  if (!rank) return undefined;
  if (rank.legend != null && rank.legend > 0) return 10_000 - rank.legend;
  if (rank.league == null || !Number.isFinite(rank.league)) return undefined;
  return rank.league * 10 - (rank.stars ?? 0);
}
