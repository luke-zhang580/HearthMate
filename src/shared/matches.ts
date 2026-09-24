/**
 * 战绩列表 / 明细的纯函数（渲染层 appMatches 用）。
 *
 * 口径单源（C1-11）：胜率 / W-L / 时长桶 / 月份键 / 对手名筛选的口径源是 Rust
 * `hm_data::matches::record`（服务端全量摘要 get-match-summary 按它算）。渲染层要对本地已加载的
 * 记录现算（离线筛选、摘要回来之前的回退），所以保留复刻，但与 Rust 由生成的对拍向量逐条锁住
 * （src/shared/contract/vectors.ts ↔ src/test/contractVectors.test.ts）。
 */
import type { RankMedal } from './contract/index.js';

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

/** 天梯五段（StarLevel 每 10 级一段），与 locales 的 `rank.<tier>` 同名 */
export const RANK_TIERS = ['bronze', 'silver', 'gold', 'platinum', 'diamond'] as const;
export type RankTier = (typeof RANK_TIERS)[number];

/**
 * StarLevel 上界：1 = 青铜 10 … 50 = 钻石 1（IR2-C-01）。也是量程标记 `starScale` 唯一认的值
 *（口径源 Rust `hm_data::matches::record::RANK_STAR_LEVEL_MAX`）。
 */
export const RANK_STAR_LEVEL_MAX = 50;

/**
 * 段位徽章是否不可靠（IR2-C-01，R2 只读兼容）。旧版本落库把 `stars` 夹到 0–10，白银及以上全被压成 10；
 * 本版起宿主写入时带量程标记 `starScale: 50`。判据：没有传说名次、`stars === 10`、且没有量程标记——
 * 分不清是真青铜 1 还是被夹过的更高段位，不按它编段位。
 * 旧记录的 `stars` 1–9 没被夹过（StarLevel 1–9 本就 ≤ 10），照常可信；11–50 只可能是新口径写的。
 * 不用「league 缺失」作判据：侧车每次都读 LeagueId，旧记录的 league 与新记录一样都在，被夹的是 stars。
 */
export function rankMedalUnreliable(rank: RankMedal | undefined): boolean {
  if (!rank) return false;
  if (rank.legend != null && rank.legend > 0) return false;
  return rank.stars === 10 && rank.starScale !== RANK_STAR_LEVEL_MAX;
}

/**
 * 段位徽章 → 可读的段位（D1-20 / D2-10）：侧车读的 `stars` 是 HS 的 StarLevel（1 = 青铜 10 …
 * 50 = 钻石 1，51 起传说），`league` 是天梯联赛 id（LeagueId），不是段位。传说名次优先；
 * 缺值 / 越界（含「传说但没名次」）/ 不可靠的旧记录（见 rankMedalUnreliable）返回 null，不凭空编段位。
 */
export function rankMedalParts(
  rank: RankMedal | undefined,
): { legend: number } | { tier: RankTier; n: number } | null {
  if (!rank) return null;
  if (rank.legend != null && rank.legend > 0) return { legend: rank.legend };
  if (rankMedalUnreliable(rank)) return null;
  const level = rank.stars;
  if (level == null || !Number.isInteger(level) || level < 1 || level > RANK_STAR_LEVEL_MAX) {
    return null;
  }
  return { tier: RANK_TIERS[Math.floor((level - 1) / 10)]!, n: 10 - ((level - 1) % 10) };
}

/** 传奇名次的 sanitize 上限（与 Rust sanitize_match_rank 的 clamp(legend, 1, 20_000) 同源）。 */
const MATCH_RANK_LEGEND_MAX = 20_000;
/**
 * 传奇分基数（P2-31）：任何传奇名次的分数都严格高于任何非传奇分数。
 * 非传奇分域是 StarLevel 1–50（IR2-C-01），传奇分恒 ≥ 基数 − 20_000 = 51。
 */
export const MATCH_RANK_LEGEND_BASE = MATCH_RANK_LEGEND_MAX + RANK_STAR_LEVEL_MAX + 1;

/**
 * 段位曲线：传奇名次越小越好；非传奇按 StarLevel 单调（1 = 青铜 10 … 50 = 钻石 1，越高越好）。
 * 两个分域互不重叠（传奇恒 ≥ 51，非传奇恒 ≤ 50），折线的高低与真实段位序一致。
 * `league` 是联赛 id、不是段位，不参与打分（IR2-C-01：旧实现按 league×10−stars 打分，
 * 青铜段方向是反的，且同联赛里一律画成直线）。读不出段位 / 不可靠的旧记录返回 undefined（不进折线）。
 * legend 超出 sanitize 上限（未净化的侧车脏值）先夹到上限，避免掉出传奇域。
 */
export function matchRankScore(rank: RankMedal | undefined): number | undefined {
  if (!rank) return undefined;
  if (rank.legend != null && rank.legend > 0) {
    return MATCH_RANK_LEGEND_BASE - Math.min(rank.legend, MATCH_RANK_LEGEND_MAX);
  }
  return rankMedalParts(rank) ? rank.stars : undefined;
}

/**
 * 是否战棋类对局：覆盖全部战棋变体 GT_BATTLEGROUNDS / _FRIENDLY / _DUO / _DUO_FRIENDLY / _DUO_VS_AI / _AI …
 * 主进程（powerLog / tracker / stats）与渲染层（悬浮层计数器、战绩图表）单源（O-03）。
 */
export function isBattlegroundsType(gt?: string): boolean {
  return !!gt && gt.startsWith('GT_BATTLEGROUNDS');
}

/** 战绩活动集上限（D-01）：超出即滚动归档到 matches.archive.jsonl；page / summary / CSV 只基于活动集。 */
export const MATCH_ACTIVE_RECORDS_MAX = 2000;
/**
 * 渲染层「加载更早」每次向主进程请求的条数（跨 IPC 的完整记录数，D-10）。
 * 与下面的显示步长是两件事：请求量决定 IPC 负载，显示步长决定一次多渲染多少行。
 */
export const MATCH_PAGE_SIZE = 200;
/** 渲染层「加载更早」每次放宽的本地显示上限 */
export const MATCH_DISPLAY_STEP = 200;

/** ts → YYYY-MM（本地时区）。口径源 Rust `match_month_key`（C1-11 对拍） */
export function matchMonthKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

/** 已汇总 W/L 的胜率（与 matchWlOf.rate 同公式） */
export function matchRateFromWl(w: number, l: number): number {
  const decided = w + l;
  return decided ? Math.round((w / decided) * 100) : 0;
}

/** 一组记录的战绩汇总。平局不进胜率分母 */
export function matchWlOf(recs: readonly { result: string }[]): {
  w: number;
  l: number;
  tied: number;
  decided: number;
  total: number;
  rate: number;
} {
  let w = 0;
  let l = 0;
  let tied = 0;
  for (const m of recs) {
    if (m.result === 'WON') w++;
    else if (m.result === 'LOST') l++;
    else if (m.result === 'TIED') tied++;
  }
  const total = recs.length;
  const decided = w + l;
  return { w, l, tied, decided, total, rate: matchRateFromWl(w, l) };
}

/**
 * 主窗战绩行键（recordKey / `source:` / `ts:`）。
 * 不是 stats.matchRecordKey（`source:` / sha256 `legacy:`），两者不要合并。
 */
export function matchUiRecordKey(record: {
  recordKey?: string;
  sourceKey?: string;
  ts: number;
}): string {
  return record.recordKey ?? (record.sourceKey ? `source:${record.sourceKey}` : `ts:${record.ts}`);
}

/** 战绩时长桶：<5 分钟 / 5–15 分钟 / >15 分钟（口径源 Rust `match_duration_bucket`，C1-11 对拍） */
export function matchDurationBucket(sec: number): 'short' | 'mid' | 'long' {
  if (sec < 300) return 'short';
  if (sec <= 900) return 'mid';
  return 'long';
}

/** 主窗战绩缓存上限（含 timeline / played 的完整记录；D-10）：与活动集上限一致，达到后不再向后翻页 */
export const MATCH_CACHE_MAX = MATCH_ACTIVE_RECORDS_MAX;

/** 是否还能向后翻页：服务端还有更早记录，且本地缓存未达上限 */
export function matchesCanLoadOlder(
  cacheLen: number,
  total: number,
  max = MATCH_CACHE_MAX,
): boolean {
  return cacheLen < total && cacheLen < max;
}

/** 分页返回的 total 兜底：服务端 total 为 0/缺失时不得低于本地已知条数（否则「加载更早」永久隐藏） */
export function matchesTotalFromPage(pageTotal: number | undefined, knownLen: number): number {
  const total = Number(pageTotal);
  return Math.max(Number.isFinite(total) ? total : 0, knownLen);
}

/**
 * 版本号刷新（一局落库 / 侧车补录抬 matchesRevision）拿回最新一页时，保住「加载更早」已翻出的
 * 更早记录（D1-17）。两边都按时间升序；返回合并后的缓存，或 null 表示应整页替换：
 *   · 总数变少（清除 / 归档）——旧记录可能已被删，不能留；
 *   · 新页没有占满一页——新页就是全集；
 *   · 新旧两页没有交集——中间可能隔着没拉到的记录，拼起来会错位。
 * 保留的只是旧缓存里「早于新页第一条」的那一段（按键找新页第一条在旧缓存里的位置）。
 */
export function mergeRefreshedMatchPage<T>(
  prev: readonly T[],
  prevTotal: number,
  fresh: readonly T[],
  freshTotal: number,
  pageSize: number,
  keyOf: (record: T) => string,
): T[] | null {
  if (!prev.length || fresh.length < pageSize) return null;
  if (!(freshTotal >= prevTotal)) return null;
  const firstFresh = keyOf(fresh[0]!);
  const at = prev.findIndex((r) => keyOf(r) === firstFresh);
  if (at <= 0) return null;
  return [...prev.slice(0, at), ...fresh];
}

/**
 * 筛选下拉选项：优先服务端 facet（全集）；缺失时回退本地缓存去重排序；
 * 无论哪条路径，当前选中值都必须保留在选项里，否则 fillSelect 会把它清掉并发出无筛选查询（R-05）。
 */
export function facetOptions(
  facet: readonly string[] | undefined,
  fallback: readonly (string | undefined)[],
  keep: string,
): string[] {
  const base = facet ? [...facet] : [...new Set(fallback.filter((v): v is string => !!v))].sort();
  if (keep && !base.includes(keep)) return [...base, keep].sort();
  return base;
}

/**
 * 回放方向键的目标记录：优先当前焦点；否则取最近一个仍展开且处于步进态的记录；
 * 已折叠行的游标不再被方向键驱动（R-09）。
 */
export function replayArrowTarget(
  focus: string,
  stepKeys: Iterable<string>,
  expanded: ReadonlySet<string>,
): string | null {
  const keys = [...stepKeys];
  if (focus && keys.includes(focus) && expanded.has(focus)) return focus;
  for (let i = keys.length - 1; i >= 0; i--) {
    const key = keys[i]!;
    if (expanded.has(key)) return key;
  }
  return null;
}

/** 折叠一行时同步删掉它的回放游标（R-10）；返回是否有游标被删 */
export function dropReplayCursor(steps: Map<string, number>, recordKey: string): boolean {
  return steps.delete(recordKey);
}

/** 战绩摘要请求所有权（R06）：失效旧请求时必须释放在途键，否则同键刷新会永久被跳过。 */
interface MatchSummaryReqCtl {
  matchesSummarySeq: number;
  matchesSummaryInFlightKey: string | null;
}

export function invalidateMatchSummaryReq(ctl: MatchSummaryReqCtl): void {
  ctl.matchesSummarySeq++;
  ctl.matchesSummaryInFlightKey = null;
}

/** 同键已在途则跳过；否则占有该键并返回本次序号 */
export function beginMatchSummaryReq(ctl: MatchSummaryReqCtl, key: string): number | null {
  if (ctl.matchesSummaryInFlightKey === key) return null;
  const seq = ++ctl.matchesSummarySeq;
  ctl.matchesSummaryInFlightKey = key;
  return seq;
}

export function acceptMatchSummaryReq(
  ctl: MatchSummaryReqCtl,
  seq: number,
  reqKey: string,
  currentKey: string,
): boolean {
  return seq === ctl.matchesSummarySeq && reqKey === currentKey;
}

/** 只有当前序号的请求能清在途键，避免旧回包误清新请求 */
export function settleMatchSummaryReq(ctl: MatchSummaryReqCtl, seq: number): boolean {
  if (seq !== ctl.matchesSummarySeq) return false;
  ctl.matchesSummaryInFlightKey = null;
  return true;
}
