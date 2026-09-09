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

/** 战绩活动集上限（D-01）：超出即滚动归档到 matches.archive.jsonl；page / summary / CSV 只基于活动集。 */
export const MATCH_ACTIVE_RECORDS_MAX = 2000;
/** 分页 IPC 单页缺省 / 上限（服务端夹紧口径） */
export const MATCH_PAGE_DEFAULT_LIMIT = 500;
export const MATCH_PAGE_MAX_LIMIT = 1000;
/**
 * 渲染层「加载更早」每次向主进程请求的条数（跨 IPC 的完整记录数，D-10）。
 * 与下面的显示步长是两件事：请求量决定 IPC 负载，显示步长决定一次多渲染多少行。
 */
export const MATCH_PAGE_SIZE = 200;
/** 渲染层「加载更早」每次放宽的本地显示上限 */
export const MATCH_DISPLAY_STEP = 200;
