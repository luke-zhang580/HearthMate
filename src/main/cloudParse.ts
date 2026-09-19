/**
 * Firestone 云统计：解析、切片选择、展示辅助。不含网络/磁盘。
 */
import type { MetaCardStats } from './metaStats';
import { ARENA_CLASS_CONTEXTS } from '../shared/arena.js';

export { ARENA_CLASS_CONTEXTS };
import { ARENA_TIME_SLICE, arenaOverlayTimeSlice, type CloudSlice } from './cloudSlices';
import { cardIdLookupKeys, stripSetPrefix } from '../shared/cardId.js';
import type { CloudEndpointsConfig } from './cloudEndpoints';
import { compareKey } from './collate';

export const CLOUD_CACHE_TTL_MS = 12 * 60 * 60 * 1000;
/** 全失败或部分切片缺失时的短退避基数，而不是等下一个 12h 周期 */
export const CLOUD_STATS_RETRY_MS = 60_000;
/** 连续失败指数退避上限：避免明细 404 时每分钟 12 连发打满公开 CDN */
export const CLOUD_RETRY_MAX_MS = 30 * 60 * 1000;

/**
 * 失败重试间隔：base × 2^failCount，封顶 30 分钟。
 * failCount=0 即首次重试，仍用基础间隔；成功刷新后调用方须归零。
 */
export function cloudRetryBackoffMs(
  failCount: number,
  baseMs = CLOUD_STATS_RETRY_MS,
  maxMs = CLOUD_RETRY_MAX_MS,
): number {
  const n = Number.isFinite(failCount) ? Math.max(0, Math.floor(failCount)) : 0;
  const base = Number.isFinite(baseMs) && baseMs > 0 ? baseMs : CLOUD_STATS_RETRY_MS;
  const cap = Number.isFinite(maxMs) && maxMs > 0 ? maxMs : CLOUD_RETRY_MAX_MS;
  const delay = base * 2 ** n;
  return Number.isFinite(delay) ? Math.min(cap, delay) : cap;
}

/**
 * 启动首刷延迟：有磁盘缓存则等到 TTL 到期，避免「启动立刻再等一整段 TTL」。
 * 无缓存 / 年龄非法 / 已过期 → 0（立即预热）。
 */
export function cloudStartupDelayMs(
  cacheAgeMs: number | undefined,
  ttlMs = CLOUD_CACHE_TTL_MS,
): number {
  const ttl = Number.isFinite(ttlMs) && ttlMs >= 0 ? ttlMs : CLOUD_CACHE_TTL_MS;
  if (cacheAgeMs == null || !Number.isFinite(cacheAgeMs) || cacheAgeMs < 0) return 0;
  return Math.max(0, ttl - cacheAgeMs);
}
/** 卡组变化立刻作废旧切片；仅合并新请求 */
export const CLOUD_DECK_REFRESH_MS = 500;
/**
 * 竞技场「表/参考榜」最低分母。Firestone 图鉴页 MIN_STATS_THRESHOLD = 100。
 * 直播三选一展示不走这个门槛（overlay 有分母就画，用 lowData 标样本少）。
 */
export const ARENA_MIN_WR_SAMPLE = 100;
/** Firestone overlay：inStartingDeck 少于 1000 标 low-data */
export const ARENA_OVERLAY_LOW_DATA = 1000;
/** 构筑单卡指标可作为确定性建议展示的最低分母 */
export const CONSTRUCTED_MIN_CARD_SAMPLE = 30;
/** 构筑聚合至少覆盖 75% 的目标原型才允许替换旧聚合缓存 */
export const CONSTRUCTED_MIN_DETAIL_COVERAGE = 0.75;

export const CONSTRUCTED_FORMATS = ['standard', 'wild'] as const;
export type ConstructedFormat = (typeof CONSTRUCTED_FORMATS)[number];
export const CONSTRUCTED_FORMAT: ConstructedFormat = 'standard';

/** 构筑云表 format：只在标准/狂野对局跟对局走；竞技场/战棋/酒馆保持 standard，避免误切表。 */
export function constructedCloudFormat(
  inGame?: boolean,
  gameType?: string | null,
  formatType?: string | null,
): ConstructedFormat {
  if (!inGame) return CONSTRUCTED_FORMAT;
  const gt = gameType ?? '';
  if (gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA') return CONSTRUCTED_FORMAT;
  if (gt.startsWith('GT_BATTLEGROUNDS')) return CONSTRUCTED_FORMAT;
  if (gt === 'GT_TAVERNBRAWL') return CONSTRUCTED_FORMAT;
  return formatType === 'FT_WILD' ? 'wild' : CONSTRUCTED_FORMAT;
}

/** 标准沿用旧缓存键；狂野加 wild- 前缀，避免两套表互相覆盖。 */
export function constructedCacheSliceKey(format: string, rank: string, time: string): string {
  return format === 'wild' ? `wild-${rank}-${time}` : `${rank}-${time}`;
}

/**
 * 战棋英雄环境统计。
 * 来源：bgs/hero-stats/.../overview-from-hourly.gz.json
 * placementDistribution: { rank, percentage }[]，percentage 已是 0–100。
 */
export interface BgHeroCloudStat {
  avgPlace: number;
  /** 缺 placementDistribution 或无有效 rank≤4 项时不设，避免 UI 把 0 当成「前四率 0%」 */
  top4?: number;
  /** 缺 placementDistribution 或无有效 rank===1 项时不设 */
  top1?: number;
  n: number;
}

/**
 * 竞技场卡牌环境统计（比率已换算为 0–100）。
 * 实测 arena/stats/cards/{mode}/last-patch/global.gz.json：
 *   { lastUpdated, context, stats: [{ cardId, stats: { drawn, drawnThenWin, decksWithCard, decksWithCardThenWin, ... } }] }
 * draft 端点 arena/stats/draft/... 提供 pickRate（statsByWins['0'].picked/offered）。
 */
export interface ArenaCardCloudStat {
  drawnWr?: number;
  drawnN?: number;
  deckWr?: number;
  deckN?: number;
  playedWr?: number;
  playedN?: number;
  inStartingDeck?: number;
  /** Firestone：0 胜档 picked/offered */
  pickRate?: number;
  offeredN?: number;
  pickedN?: number;
  /** Firestone：6 胜档（缺省回退 3 胜）picked/offered */
  pickRateHighWins?: number;
  offeredHighN?: number;
}

export interface ArenaClassCloudStat {
  playerClass: string;
  games: number;
  wins: number;
  wr: number;
}

/** 构筑原型胜率（wr 为 0–100；n 为场次） */
export interface ConstructedArchetypeCloudStat {
  wr: number;
  n: number;
}

export interface CacheEnvelope<T> {
  fetchedAt: number;
  data: T;
}

export type FetchFn = (url: string, init?: RequestInit) => Promise<Response>;

export interface CloudStatsServiceOptions {
  /** 可注入 fetch（测试用） */
  fetchFn?: FetchFn;
  /** 可注入时钟（测试 TTL） */
  now?: () => number;
  /** 初始开关；默认 false，关闭时全部公开方法返回 null */
  enabled?: boolean;
  /** 端点配置；协调层用 loadCloudEndpointsConfig(userData/cloud-endpoints.json) 注入，缺省内置 */
  endpoints?: CloudEndpointsConfig;
  /** Firestone 解包里的 patches.json；缺省用内置 PATCHES_CONFIG_URL */
  patchesUrl?: string;
}

/** 判断缓存是否仍在 TTL 内 */
export function isCacheFresh(fetchedAt: number, now: number, ttlMs = CLOUD_CACHE_TTL_MS): boolean {
  return (
    Number.isFinite(fetchedAt) &&
    Number.isFinite(now) &&
    Number.isFinite(ttlMs) &&
    ttlMs >= 0 &&
    fetchedAt <= now &&
    now - fetchedAt < ttlMs
  );
}

/** 包裹磁盘缓存 */
export function wrapCache<T>(data: T, fetchedAt: number): CacheEnvelope<T> {
  return { fetchedAt, data };
}

/** placement 百分比：必须是有限数且落在 0–100，否则当畸形丢掉。 */
function placementPct(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 100
    ? value
    : undefined;
}

function clampPctSum(sum: number): number {
  if (!Number.isFinite(sum)) return 0;
  return Math.min(100, Math.max(0, sum));
}

/**
 * 战棋英雄 JSON → Map。
 * top1/top4 = placementDistribution 中 rank===1 / rank≤4 的 percentage 之和；
 * 分布缺失或全无有效项时不设字段（undefined），避免被渲染成 0%。
 */
export function parseBgHeroStats(json: unknown): Map<string, BgHeroCloudStat> {
  const out = new Map<string, BgHeroCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const heroes = (json as { heroStats?: unknown }).heroStats;
  if (!Array.isArray(heroes)) return out;
  for (const h of heroes) {
    if (!h || typeof h !== 'object') continue;
    const row = h as {
      heroCardId?: unknown;
      averagePosition?: unknown;
      dataPoints?: unknown;
      placementDistribution?: unknown;
    };
    const id = typeof row.heroCardId === 'string' ? row.heroCardId : '';
    if (!id) continue;
    const avgPlace = typeof row.averagePosition === 'number' ? row.averagePosition : NaN;
    // dataPoints 放行 NaN 会把「样本未知」渲染成 NaN 场（D-14）
    const n = finiteNonNegative(row.dataPoints) ?? 0;
    if (!Number.isFinite(avgPlace)) continue;
    let top1Sum = 0;
    let top4Sum = 0;
    let hasTop1 = false;
    let hasTop4 = false;
    if (Array.isArray(row.placementDistribution)) {
      for (const p of row.placementDistribution) {
        if (!p || typeof p !== 'object') continue;
        const rank = (p as { rank?: unknown }).rank;
        const pct = placementPct((p as { percentage?: unknown }).percentage);
        if (typeof rank !== 'number' || !Number.isFinite(rank) || pct === undefined) continue;
        if (rank === 1) {
          top1Sum += pct;
          hasTop1 = true;
        }
        if (rank <= 4) {
          top4Sum += pct;
          hasTop4 = true;
        }
      }
    }
    const entry: BgHeroCloudStat = { avgPlace, n };
    if (hasTop1) entry.top1 = clampPctSum(top1Sum);
    if (hasTop4) entry.top4 = clampPctSum(top4Sum);
    out.set(id, entry);
  }
  return out;
}

/** 竞技场 match stats 原始条目 */
interface ArenaMatchStatRow {
  cardId?: string;
  stats?: {
    drawn?: number;
    drawnThenWin?: number;
    decksWithCard?: number;
    decksWithCardThenWin?: number;
    played?: number;
    playedThenWin?: number;
    inStartingDeck?: number;
  };
}

/** 竞技场 draft stats 原始条目 */
interface ArenaDraftStatRow {
  cardId?: string;
  statsByWins?: Record<string, { offered?: number; picked?: number }>;
}

function finiteNonNegative(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined;
}

const ARENA_STAT_CONTEXT_SET = new Set<string>(['global', ...ARENA_CLASS_CONTEXTS]);

/** 非法 context 回退 global，避免拼出不存在的 URL。 */
export function normalizeArenaStatContext(value: unknown): string {
  if (typeof value !== 'string') return 'global';
  const ctx = value.toLowerCase();
  return ARENA_STAT_CONTEXT_SET.has(ctx) ? ctx : 'global';
}

export function arenaEndpointSupportsContext(path: string): boolean {
  return path.includes('{context}');
}

/** draft 表两端（建键 / 取键）同用 shared/cardId 的多键（D-17）；大小写变体由 stripSetPrefix 吸收 */
function lookupDraftSample<T>(samples: Map<string, T>, cardId: string): T | undefined {
  for (const key of cardIdLookupKeys(cardId)) {
    const hit = samples.get(key);
    if (hit) return hit;
  }
  return undefined;
}

/**
 * 竞技场卡牌 JSON → Map。
 * drawnWr / deckWr / playedWr 来自 match stats；pickRate 汇总 draft 全部胜场档的 offered/picked。
 * 输出为 0–100 百分比，并保留每个比率的真实分母。
 */
export function parseArenaCardStats(
  matchJson: unknown,
  draftJson?: unknown,
): Map<string, ArenaCardCloudStat> {
  const out = new Map<string, ArenaCardCloudStat>();
  if (!matchJson || typeof matchJson !== 'object') return out;
  const stats = (matchJson as { stats?: unknown }).stats;
  if (!Array.isArray(stats)) return out;

  const draftSamples = new Map<
    string,
    {
      offeredN: number;
      pickedN?: number;
      pickRate?: number;
      offeredHighN?: number;
      pickRateHighWins?: number;
    }
  >();
  if (draftJson && typeof draftJson === 'object') {
    const dstats = (draftJson as { stats?: unknown }).stats;
    if (Array.isArray(dstats)) {
      for (const d of dstats as ArenaDraftStatRow[]) {
        if (!d?.cardId) continue;
        const buckets = d.statsByWins;
        const zero = buckets?.['0'] ?? buckets?.[0 as unknown as string];
        const offeredN = finiteNonNegative(zero?.offered);
        if (offeredN === undefined || offeredN <= 0) continue;
        const pickedN = finiteNonNegative(zero?.picked);
        const high =
          buckets?.['6'] ??
          buckets?.[6 as unknown as string] ??
          buckets?.['3'] ??
          buckets?.[3 as unknown as string];
        const offeredHighN = finiteNonNegative(high?.offered);
        const pickedHighN = finiteNonNegative(high?.picked);
        const sample: {
          offeredN: number;
          pickedN?: number;
          pickRate?: number;
          offeredHighN?: number;
          pickRateHighWins?: number;
        } = { offeredN };
        if (pickedN !== undefined && pickedN <= offeredN) {
          sample.pickedN = pickedN;
          sample.pickRate = (100 * pickedN) / offeredN;
        }
        if (offeredHighN !== undefined && offeredHighN > 0) {
          sample.offeredHighN = offeredHighN;
          if (pickedHighN !== undefined && pickedHighN <= offeredHighN) {
            sample.pickRateHighWins = (100 * pickedHighN) / offeredHighN;
          }
        }
        for (const key of cardIdLookupKeys(d.cardId)) {
          if (!draftSamples.has(key)) draftSamples.set(key, sample);
        }
      }
    }
  }

  for (const row of stats as ArenaMatchStatRow[]) {
    if (!row?.cardId || !row.stats) continue;
    const s = row.stats;
    const entry: ArenaCardCloudStat = {};
    const drawnN = finiteNonNegative(s.drawn);
    const drawnWins = finiteNonNegative(s.drawnThenWin);
    if (drawnN !== undefined && drawnN > 0) {
      entry.drawnN = drawnN;
      if (drawnWins !== undefined && drawnWins <= drawnN) {
        entry.drawnWr = (100 * drawnWins) / drawnN;
      }
    }
    const deckN = finiteNonNegative(s.decksWithCard);
    const deckWins = finiteNonNegative(s.decksWithCardThenWin);
    if (deckN !== undefined && deckN > 0) {
      entry.deckN = deckN;
      if (deckWins !== undefined && deckWins <= deckN) {
        entry.deckWr = (100 * deckWins) / deckN;
      }
    }
    const playedN = finiteNonNegative(s.played);
    const playedWins = finiteNonNegative(s.playedThenWin);
    if (playedN !== undefined && playedN > 0) {
      entry.playedN = playedN;
      if (playedWins !== undefined && playedWins <= playedN) {
        entry.playedWr = (100 * playedWins) / playedN;
      }
    }
    const startN = finiteNonNegative(s.inStartingDeck);
    if (startN !== undefined && startN > 0) entry.inStartingDeck = startN;
    const draft = lookupDraftSample(draftSamples, row.cardId);
    if (draft) {
      entry.offeredN = draft.offeredN;
      if (draft.pickedN !== undefined) entry.pickedN = draft.pickedN;
      if (draft.pickRate !== undefined) entry.pickRate = draft.pickRate;
      if (draft.offeredHighN !== undefined) entry.offeredHighN = draft.offeredHighN;
      if (draft.pickRateHighWins !== undefined) entry.pickRateHighWins = draft.pickRateHighWins;
    }
    if (
      entry.drawnN === undefined &&
      entry.deckN === undefined &&
      entry.playedN === undefined &&
      entry.offeredN === undefined
    ) {
      continue;
    }
    out.set(row.cardId, entry);
  }
  return out;
}

/**
 * Firestone 职业总表：同一 playerClass 可能有多条（不同英雄技能），按场次加权合并。
 */
export function parseArenaClassStats(json: unknown): Map<string, ArenaClassCloudStat> {
  const out = new Map<string, ArenaClassCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const list = (json as { stats?: unknown }).stats;
  if (!Array.isArray(list)) return out;
  for (const raw of list) {
    if (!raw || typeof raw !== 'object') continue;
    const row = raw as { playerClass?: unknown; totalGames?: unknown; totalsWins?: unknown };
    if (typeof row.playerClass !== 'string' || !row.playerClass) continue;
    const games = finiteNonNegative(row.totalGames);
    const wins = finiteNonNegative(row.totalsWins);
    if (games === undefined || games <= 0 || wins === undefined || wins > games) continue;
    const key = row.playerClass.toLowerCase();
    const prev = out.get(key);
    const nextGames = (prev?.games ?? 0) + games;
    const nextWins = (prev?.wins ?? 0) + wins;
    out.set(key, {
      playerClass: key,
      games: nextGames,
      wins: nextWins,
      wr: (100 * nextWins) / nextGames,
    });
  }
  return out;
}

/** 职业梯队：按胜率降序，场次作次序。空表返回空数组而不是 null。 */
export function arenaClassLadderOf(
  stats: Map<string, ArenaClassCloudStat> | null | undefined,
): { playerClass: string; games: number; wins: number; wr: number }[] {
  if (!stats?.size) return [];
  return [...stats.values()]
    .filter((row) => row.games > 0 && Number.isFinite(row.wr))
    .sort((a, b) => b.wr - a.wr || b.games - a.games)
    .map((row) => ({
      playerClass: row.playerClass,
      games: row.games,
      wins: row.wins,
      wr: Math.round(row.wr * 10) / 10,
    }));
}

export function arenaClassWinrate(
  stats: Map<string, ArenaClassCloudStat> | null | undefined,
  cardClass?: string,
): number | undefined {
  if (!stats || !cardClass) return undefined;
  const row = stats.get(cardClass.toLowerCase());
  if (!row || row.games <= 0 || !Number.isFinite(row.wr)) return undefined;
  return row.wr;
}

/** 竞技场选牌参考条目（wr 已是 0–100） */
export interface ArenaRefCard {
  cardId: string;
  name: string;
  cost: number;
  klass: string;
  wr: number;
  pickRate?: number;
  /** wr 来自 deckWr 还是 drawnWr（deck 优先） */
  wrKind: 'deck' | 'drawn';
  /** 当前 wr 对应的真实样本数 */
  n: number;
  deckN?: number;
  drawnN?: number;
  offeredN: number;
  /** 排序使用的 95% Wilson 下界（0–100） */
  wrLowerBound: number;
}

export type ArenaCardLookup = (cardId: string) =>
  | {
      name?: string;
      cost?: number;
      cardClass?: string;
      classes?: string[];
      type?: string;
      collectible?: boolean;
    }
  | undefined;

/** 二项比例的 Wilson 95% 下界；百分比输入/输出均为 0–100。 */
export function wilsonLowerBound(wr: number, n: number, z = 1.96): number {
  if (!Number.isFinite(wr) || !Number.isFinite(n) || !Number.isFinite(z) || n <= 0 || z <= 0) {
    return 0;
  }
  const p = Math.min(1, Math.max(0, wr / 100));
  const z2 = z * z;
  const denominator = 1 + z2 / n;
  const centre = p + z2 / (2 * n);
  const margin = z * Math.sqrt((p * (1 - p) + z2 / (4 * n)) / n);
  return (100 * (centre - margin)) / denominator;
}

/**
 * 从云端竞技场统计筛出某职业+中立的可选卡，按胜率 Wilson 下界取前 limit 张。
 * deck 样本达标时优先 deckWr，否则回退达标的 drawnWr；缺 name/cost 时用 cardId / 0。
 * klass 为空时不过滤职业（全量取前 limit）。
 */
export function topArenaCardsForClass(
  stats: Map<string, ArenaCardCloudStat>,
  lookup: ArenaCardLookup,
  klass: string | undefined,
  limit = 30,
): ArenaRefCard[] {
  const want = klass ? klass.toUpperCase() : undefined;
  const rows: ArenaRefCard[] = [];
  for (const [cardId, st] of stats) {
    // draft 端点没有 offered 样本的条目不是当前模式可选牌，不能进入推荐。
    const offeredN = st.offeredN;
    if (offeredN == null || !Number.isFinite(offeredN) || offeredN <= 0) continue;
    const info = lookup(cardId);
    const cardType = info?.type?.toUpperCase();
    if (/^HERO_/i.test(cardId) || cardType === 'HERO' || cardType === 'HERO_POWER') continue;

    const deckEligible =
      st.deckWr != null &&
      Number.isFinite(st.deckWr) &&
      st.deckN != null &&
      Number.isFinite(st.deckN) &&
      st.deckN >= ARENA_MIN_WR_SAMPLE;
    const drawnEligible =
      st.drawnWr != null &&
      Number.isFinite(st.drawnWr) &&
      st.drawnN != null &&
      Number.isFinite(st.drawnN) &&
      st.drawnN >= ARENA_MIN_WR_SAMPLE;
    const wrKind: 'deck' | 'drawn' | undefined = deckEligible
      ? 'deck'
      : drawnEligible
        ? 'drawn'
        : undefined;
    if (!wrKind) continue;
    const wr = wrKind === 'deck' ? st.deckWr! : st.drawnWr!;
    const n = wrKind === 'deck' ? st.deckN! : st.drawnN!;
    const classes = (info?.classes ?? []).map((klass) => klass.toUpperCase()).filter(Boolean);
    const cc =
      (info?.cardClass ?? (classes.length ? classes[0] : 'NEUTRAL')).toUpperCase() || 'NEUTRAL';
    if (want && (classes.length > 0 ? !classes.includes(want) : cc !== want && cc !== 'NEUTRAL')) {
      continue;
    }
    const cost = typeof info?.cost === 'number' && Number.isFinite(info.cost) ? info.cost : 0;
    const row: ArenaRefCard = {
      cardId,
      name: info?.name || cardId,
      cost,
      klass: want && classes.includes(want) ? want : cc,
      wr,
      wrKind,
      n,
      offeredN,
      wrLowerBound: wilsonLowerBound(wr, n),
    };
    if (st.deckN != null && Number.isFinite(st.deckN)) row.deckN = st.deckN;
    if (st.drawnN != null && Number.isFinite(st.drawnN)) row.drawnN = st.drawnN;
    if (st.pickRate != null && Number.isFinite(st.pickRate)) row.pickRate = st.pickRate;
    rows.push(row);
  }
  rows.sort(
    (a, b) =>
      b.wrLowerBound - a.wrLowerBound || b.n - a.n || b.wr - a.wr || compareKey(a.cardId, b.cardId),
  );
  return rows.slice(0, Math.max(0, limit));
}

/**
 * 构筑原型概览 → Map。
 * 实测 standard/legend-diamond/last-patch/overview-from-hourly.gz.json：
 *   archetypeStats: [{ name, winrate(0–1), totalGames, ... }]
 */
/**
 * 上游胜率单位按整份 payload 判定（D-14）：全部有限值 ≤ 1 视为 0–1 比例，否则视为已是百分比。
 * 此前逐行 `wrRaw <= 1` 启发式：上游改成百分比后 ≤1% 的原型会被乘 100 变成 100%。
 * 返回换算函数（输出 0–100，比例换算四舍五入到两位避免浮点毛刺）。
 */
export function winrateScaleOf(values: readonly (number | undefined)[]): (raw: number) => number {
  let fraction = true;
  let any = false;
  for (const v of values) {
    if (v === undefined || !Number.isFinite(v)) continue;
    any = true;
    if (v > 1) {
      fraction = false;
      break;
    }
  }
  if (!any || !fraction) return (raw) => raw;
  return (raw) => Math.round(raw * 10000) / 100;
}

export function parseConstructedArchetypes(
  json: unknown,
): Map<string, ConstructedArchetypeCloudStat> {
  const out = new Map<string, ConstructedArchetypeCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const list = (json as { archetypeStats?: unknown }).archetypeStats;
  if (!Array.isArray(list)) return out;
  const rows: { name: string; wrRaw: number; n: number }[] = [];
  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    const row = a as { name?: unknown; winrate?: unknown; totalGames?: unknown };
    const name = typeof row.name === 'string' ? row.name : '';
    if (!name) continue;
    const wrRaw = typeof row.winrate === 'number' ? row.winrate : NaN;
    if (!Number.isFinite(wrRaw)) continue;
    rows.push({ name, wrRaw, n: finiteNonNegative(row.totalGames) ?? 0 });
  }
  const scale = winrateScaleOf(rows.map((r) => r.wrRaw));
  for (const r of rows) out.set(r.name, { wr: scale(r.wrRaw), n: r.n });
  return out;
}

/** 构筑 archetype 明细中的单卡统计（可选：合入本地 metaStats） */
export interface ConstructedCardDataRow {
  cardId?: string;
  inStartingDeck?: number;
  drawn?: number;
  drawnThenWin?: number;
  drawnBeforeMulligan?: number;
  keptInMulligan?: number;
  inHandAfterMulligan?: number;
  inHandAfterMulliganThenWin?: number;
}

/** Firestone 明细里 coin=后手（有幸运币），play=先手 */
export type ConstructedCoinPlay = 'coin' | 'play';

/**
 * 调度切片：先后手 / 对手职业。来自已拉的原型明细 `coinPlayInfo` / `matchupInfo`，
 * 不另发明端点。组合起手（3–4 张联合留牌）不在这份 JSON 里，不得用独立留牌率相乘伪造。
 */
export interface ConstructedMulliganSlice {
  coinPlay?: ConstructedCoinPlay;
  opponentClass?: string;
}

/** 只接受已核实的先后手与非空对手职业；其它值不进切片。 */
export function constructedMulliganSliceFrom(
  coinPlay?: string | null,
  opponentClass?: string | null,
): ConstructedMulliganSlice {
  const slice: ConstructedMulliganSlice = {};
  if (coinPlay === 'coin' || coinPlay === 'play') slice.coinPlay = coinPlay;
  if (opponentClass) slice.opponentClass = opponentClass;
  return slice;
}

export type CloudFetchSizes = {
  bg: number;
  arena: number;
  arenaUg: number;
  archetypes: number;
  constructed: boolean;
};

export function cloudFetchHasAny(sizes: CloudFetchSizes): boolean {
  return (
    sizes.bg > 0 ||
    sizes.arena > 0 ||
    sizes.arenaUg > 0 ||
    sizes.archetypes > 0 ||
    sizes.constructed
  );
}

/** 任一切片缺失则短退避重试，而不是等下一个 12h 周期 */
export function cloudFetchIncomplete(sizes: CloudFetchSizes): boolean {
  return (
    sizes.bg <= 0 ||
    sizes.arena <= 0 ||
    sizes.arenaUg <= 0 ||
    sizes.archetypes <= 0 ||
    !sizes.constructed
  );
}

export function cloudMapIfNonEmpty<K, V>(map: Map<K, V> | null | undefined): Map<K, V> | undefined {
  return map?.size ? map : undefined;
}

export function cloudMapSize(map: { size: number } | null | undefined): number {
  return map?.size ?? 0;
}

export function cloudStatsShouldEnable(enabled: boolean): boolean {
  return !!enabled;
}

/** 把 Firestone 英雄场均/前四贴到本地战棋 VM；无云数据时返回原数组引用 */
export function mergeBgHeroCloudStats<T extends { heroCardId: string }>(
  heroes: T[],
  cloud: Map<string, BgHeroCloudStat> | null | undefined,
): Array<
  T & {
    avgPlace?: number;
    top4Pct?: number;
    top1Pct?: number;
    cloudN?: number;
  }
> {
  if (!cloud?.size) return heroes;
  return heroes.map((h) => {
    const st = cloud.get(h.heroCardId);
    if (!st) return h;
    return {
      ...h,
      avgPlace: st.avgPlace,
      cloudN: st.n,
      // 缺分布时不透出 0，渲染端用 `??` / 有限数判断即可隐藏，避免插值出「0%」
      ...(st.top4 != null && Number.isFinite(st.top4) ? { top4Pct: st.top4 } : {}),
      ...(st.top1 != null && Number.isFinite(st.top1) ? { top1Pct: st.top1 } : {}),
    };
  });
}

export function withMergedBgHeroCloud<T extends { heroes: H }, H>(bg: T, mergedHeroes: H): T {
  if (mergedHeroes === bg.heroes) return bg;
  return { ...bg, heroes: mergedHeroes };
}

/** 卡组码里 initial>0 的 cardId，排序后作云统计重合度键 */
export function constructedDeckCardIds(
  cards: readonly { initial: number; cardId: string }[] | null | undefined,
): string[] {
  if (!cards) return [];
  return cards
    .filter((card) => card.initial > 0)
    .map((card) => card.cardId)
    .sort();
}

/** 卡组 + 环境 + 职业 + 先后手/对阵切片变化时重解析明细；不含新 URL */
export function buildConstructedRefreshKey(
  cardIds: readonly string[],
  slice: ConstructedMulliganSlice = {},
  format: string = CONSTRUCTED_FORMAT,
  heroClass: string = '',
): string {
  return `${format}\0${cardIds.join('\0')}\0#slice:${slice.coinPlay ?? ''}:${slice.opponentClass ?? ''}\0#class:${normalizeConstructedClassKey(heroClass)}`;
}

/** 刷新键去掉切片段，只留牌表 / 环境 / 职业。切片变化不得作废旧云数据。 */
export function constructedRefreshIdentityKey(key: string): string {
  return key.replace(/\0#slice:[^\0]*/, '');
}

/** 跨原型聚合只看热门 12；当前卡组职业再补若干原型，否则小众套的留牌率进不了表。 */
export const CONSTRUCTED_HOT_ARCHETYPE_LIMIT = 12;
export const CONSTRUCTED_CLASS_ARCHETYPE_LIMIT = 8;

export interface ConstructedArchetypePick {
  id: number;
  name?: string;
  totalGames?: number;
  heroCardClass?: string;
}

/**
 * 热门 12 + 本职业未进热门的若干原型。覆盖率仍按热门 12 算，职业补拉失败不得拖垮整表。
 */
export function selectConstructedArchetypesToLoad(
  list: readonly unknown[],
  heroClass?: string | null,
  hotLimit = CONSTRUCTED_HOT_ARCHETYPE_LIMIT,
  classLimit = CONSTRUCTED_CLASS_ARCHETYPE_LIMIT,
): { hot: ConstructedArchetypePick[]; all: ConstructedArchetypePick[] } {
  const valid: ConstructedArchetypePick[] = [];
  for (const raw of list) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
    const id = (raw as { id?: unknown }).id;
    if (typeof id !== 'number' || !Number.isFinite(id)) continue;
    const row = raw as {
      name?: unknown;
      totalGames?: unknown;
      heroCardClass?: unknown;
      heroClass?: unknown;
    };
    const klass =
      typeof row.heroCardClass === 'string'
        ? row.heroCardClass
        : typeof row.heroClass === 'string'
          ? row.heroClass
          : undefined;
    valid.push({
      id,
      ...(typeof row.name === 'string' ? { name: row.name } : {}),
      ...(typeof row.totalGames === 'number' ? { totalGames: row.totalGames } : {}),
      ...(klass ? { heroCardClass: klass } : {}),
    });
  }
  valid.sort((a, b) => (b.totalGames ?? 0) - (a.totalGames ?? 0));
  const capHot = Math.max(0, Math.floor(hotLimit));
  const capClass = Math.max(0, Math.floor(classLimit));
  const hot = valid.slice(0, capHot);
  const seen = new Set(hot.map((a) => a.id));
  const all = [...hot];
  const want = heroClass ? normalizeConstructedClassKey(heroClass) : '';
  if (want && capClass > 0) {
    for (const a of valid) {
      if (all.length - hot.length >= capClass) break;
      if (seen.has(a.id)) continue;
      if (normalizeConstructedClassKey(a.heroCardClass ?? '') !== want) continue;
      all.push(a);
      seen.add(a.id);
    }
  }
  return { hot, all };
}

/**
 * 先后手/对阵切片把单卡样本切瘦后，缺的留牌率/胜率从原型顶层补回。
 * 换牌一开始就会带 coinPlay，不能因此把已有留牌率打成「无统计」。
 */
export function mergeConstructedSliceFallback(
  sliced: Record<string, ConstructedCardCloudStat>,
  unsliced: Record<string, ConstructedCardCloudStat>,
): Record<string, ConstructedCardCloudStat> {
  const out: Record<string, ConstructedCardCloudStat> = { ...sliced };
  for (const [id, base] of Object.entries(unsliced)) {
    const cur = out[id];
    if (!cur) {
      out[id] = {
        ...base,
        ...(base.wr != null ? { wrSliced: false } : {}),
        ...(base.mullKeep != null ? { mullKeepSliced: false } : {}),
        ...(base.mullWr != null ? { mullWrSliced: false } : {}),
      };
      continue;
    }
    const next = { ...cur };
    const fill = (
      valueKey: 'wr' | 'mullKeep' | 'mullWr',
      nKey: 'wrN' | 'mullKeepN' | 'mullWrN',
      reliableKey: 'wrReliable' | 'mullKeepReliable' | 'mullWrReliable',
      slicedKey: 'wrSliced' | 'mullKeepSliced' | 'mullWrSliced',
    ) => {
      if (next[valueKey] == null && base[valueKey] != null) {
        next[valueKey] = base[valueKey];
        if (base[nKey] != null) next[nKey] = base[nKey];
        if (base[reliableKey] != null) next[reliableKey] = base[reliableKey];
        next[slicedKey] = false;
      }
    };
    fill('wr', 'wrN', 'wrReliable', 'wrSliced');
    fill('mullKeep', 'mullKeepN', 'mullKeepReliable', 'mullKeepSliced');
    fill('mullWr', 'mullWrN', 'mullWrReliable', 'mullWrSliced');
    out[id] = next;
  }
  return out;
}

export type ConstructedSelection =
  | { aggregate: true }
  | {
      aggregate: false;
      archetypeId: number;
      archetypeName: string;
      matchedCards: number;
      coinPlay?: ConstructedCoinPlay;
      opponentClass?: string;
    };

export function cloudArchetypesRecord(
  map: Map<string, { wr: number; n: number }>,
): Record<string, { wr: number; n: number }> {
  const out: Record<string, { wr: number; n: number }> = {};
  for (const [name, st] of map) out[name] = { wr: st.wr, n: st.n };
  return out;
}

/** 有原型或已加载构筑切片才往 AppState.cloud 挂数据 */
export function cloudStateShouldAttach(
  enabled: boolean,
  archetypeCount: number,
  constructedLoaded: boolean,
): boolean {
  return enabled && (archetypeCount > 0 || constructedLoaded);
}

export function cloudConstructedSliceShouldAttach(loaded: boolean): boolean {
  return !!loaded;
}

export function cloudSliceFromSettings(s: CloudSlice): CloudSlice {
  return {
    constructedRank: s.constructedRank,
    constructedTime: s.constructedTime,
    bgMmrSlice: s.bgMmrSlice,
    bgTimeSlice: s.bgTimeSlice,
    arenaTimeSlice: s.arenaTimeSlice ?? ARENA_TIME_SLICE,
  };
}

/** last-patch 默认再按 Firestone overlay 补丁龄改 past-3；用户显式切片不改。 */
export async function resolveArenaCloudSlice(
  settings: CloudSlice,
  loadPatch: () => Promise<{ date: string } | null>,
): Promise<CloudSlice> {
  const base = cloudSliceFromSettings(settings);
  const user = base.arenaTimeSlice ?? ARENA_TIME_SLICE;
  if (user !== 'last-patch') return base;
  let patch: { date: string } | null;
  try {
    patch = await loadPatch();
  } catch {
    patch = null;
  }
  return {
    ...base,
    arenaTimeSlice: arenaOverlayTimeSlice({ userSlice: user, patchDate: patch?.date }),
  };
}

export function cloudConstructedView(opts: {
  format: string;
  rank: string;
  time: string;
  updatedAt?: number;
  fetchedAt?: number;
  selection?: ConstructedSelection;
}): {
  source: 'Firestone';
  format: string;
  rank: string;
  time: string;
  updatedAt?: number;
  fetchedAt?: number;
  aggregate: boolean;
  archetypeId?: number;
  archetypeName?: string;
  matchedCards?: number;
  coinPlay?: ConstructedCoinPlay;
  opponentClass?: string;
} {
  const selection = opts.selection;
  return {
    source: 'Firestone',
    format: opts.format,
    rank: opts.rank,
    time: opts.time,
    aggregate: selection?.aggregate ?? true,
    ...(opts.updatedAt ? { updatedAt: opts.updatedAt } : {}),
    ...(opts.fetchedAt ? { fetchedAt: opts.fetchedAt } : {}),
    ...(selection && !selection.aggregate
      ? {
          archetypeId: selection.archetypeId,
          archetypeName: selection.archetypeName,
          matchedCards: selection.matchedCards,
          ...(selection.coinPlay ? { coinPlay: selection.coinPlay } : {}),
          ...(selection.opponentClass ? { opponentClass: selection.opponentClass } : {}),
        }
      : {}),
  };
}

/** DEATHKNIGHT / death-knight / deathknight → deathknight，与 Firestone opponentClass 对齐 */
export function normalizeConstructedClassKey(value: string): string {
  return value.replace(/[^a-z]/gi, '').toLowerCase();
}

function asConstructedCardRows(value: unknown): ConstructedCardDataRow[] | undefined {
  if (!Array.isArray(value) || value.length === 0) return undefined;
  return value as ConstructedCardDataRow[];
}

function coinPlayRows(
  info: unknown,
  coinPlay?: ConstructedCoinPlay,
): ConstructedCardDataRow[] | undefined {
  if (!coinPlay || !Array.isArray(info)) return undefined;
  const hit = info.find(
    (item) =>
      !!item && typeof item === 'object' && (item as { coinPlay?: unknown }).coinPlay === coinPlay,
  );
  if (!hit || typeof hit !== 'object') return undefined;
  return asConstructedCardRows((hit as { cardsData?: unknown }).cardsData);
}

/**
 * 从已缓存的原型明细里取切片行。优先级：对阵+先后手 → 仅对阵 → 仅先后手 → 顶层。
 * 嵌套缺失或空数组则回退，不把空切片当「该切面无数据」。
 */
export function pickConstructedSliceRows(
  detail: { cardsData?: unknown; coinPlayInfo?: unknown; matchupInfo?: unknown },
  slice?: ConstructedMulliganSlice,
): { rows: ConstructedCardDataRow[]; applied: ConstructedMulliganSlice } {
  const base = asConstructedCardRows(detail.cardsData) ?? [];
  const applied: ConstructedMulliganSlice = {};
  if (!slice?.coinPlay && !slice?.opponentClass) return { rows: base, applied };

  if (slice.opponentClass) {
    const want = normalizeConstructedClassKey(slice.opponentClass);
    const matchups = Array.isArray(detail.matchupInfo) ? detail.matchupInfo : [];
    const match = matchups.find((item) => {
      if (!item || typeof item !== 'object') return false;
      return (
        normalizeConstructedClassKey(
          String((item as { opponentClass?: unknown }).opponentClass ?? ''),
        ) === want
      );
    });
    if (match && typeof match === 'object') {
      const nestedCoin = coinPlayRows(
        (match as { coinPlayInfo?: unknown }).coinPlayInfo,
        slice.coinPlay,
      );
      if (nestedCoin) {
        return { rows: nestedCoin, applied: { opponentClass: want, coinPlay: slice.coinPlay } };
      }
      const nestedMatch = asConstructedCardRows((match as { cardsData?: unknown }).cardsData);
      if (nestedMatch) return { rows: nestedMatch, applied: { opponentClass: want } };
    }
  }

  if (slice.coinPlay) {
    const nested = coinPlayRows(detail.coinPlayInfo, slice.coinPlay);
    if (nested) return { rows: nested, applied: { coinPlay: slice.coinPlay } };
  }

  return { rows: base, applied };
}

/**
 * 构筑单卡云统计。比例字段沿用 MetaCardStats；N 字段是各自真实分母。
 * *Reliable=false 时比例不会写入，避免旧消费端把极小样本渲染为确定建议。
 */
export interface ConstructedCardCloudStat extends MetaCardStats {
  wrN?: number;
  mullKeepN?: number;
  mullWrN?: number;
  wrReliable?: boolean;
  mullKeepReliable?: boolean;
  mullWrReliable?: boolean;
  /** false：该指标从原型顶层补回，不得当切片样本可信 */
  wrSliced?: boolean;
  mullKeepSliced?: boolean;
  mullWrSliced?: boolean;
}

/**
 * 将多份 cardsData（可来自多个原型明细）加权合并为 metaStats 形状。
 * wr=抽到胜率、mullKeep=留牌率、mullWr=留牌后胜率；均为 0–100。
 */
export function parseConstructedCardStats(
  cardsDataLists: ConstructedCardDataRow[][],
): Record<string, ConstructedCardCloudStat> {
  type Acc = {
    drawn: number;
    drawnThenWin: number;
    drawnComplete: boolean;
    drawnBeforeMulligan: number;
    keptInMulligan: number;
    mullKeepComplete: boolean;
    inHandAfterMulligan: number;
    inHandAfterMulliganThenWin: number;
    mullWinComplete: boolean;
  };
  const acc = new Map<string, Acc>();
  for (const list of cardsDataLists) {
    if (!Array.isArray(list)) continue;
    for (const c of list) {
      if (!c?.cardId) continue;
      // 跨原型聚合按剥 CORE_/VAN_ 后的 id 累加（D-05）：上游同一端点混写 CORE_X 与 X 已实证
      const id = stripSetPrefix(c.cardId);
      const cur = acc.get(id) ?? {
        drawn: 0,
        drawnThenWin: 0,
        drawnComplete: true,
        drawnBeforeMulligan: 0,
        keptInMulligan: 0,
        mullKeepComplete: true,
        inHandAfterMulligan: 0,
        inHandAfterMulliganThenWin: 0,
        mullWinComplete: true,
      };
      const drawn = finiteNonNegative(c.drawn);
      if (drawn !== undefined) {
        cur.drawn += drawn;
        const wins = finiteNonNegative(c.drawnThenWin);
        if (wins !== undefined && wins <= drawn) cur.drawnThenWin += wins;
        else if (drawn > 0) cur.drawnComplete = false;
      }
      const mullN = finiteNonNegative(c.drawnBeforeMulligan);
      if (mullN !== undefined) {
        cur.drawnBeforeMulligan += mullN;
        const kept = finiteNonNegative(c.keptInMulligan);
        if (kept !== undefined && kept <= mullN) cur.keptInMulligan += kept;
        else if (mullN > 0) cur.mullKeepComplete = false;
      }
      const mullWinN = finiteNonNegative(c.inHandAfterMulligan);
      if (mullWinN !== undefined) {
        cur.inHandAfterMulligan += mullWinN;
        const wins = finiteNonNegative(c.inHandAfterMulliganThenWin);
        if (wins !== undefined && wins <= mullWinN) cur.inHandAfterMulliganThenWin += wins;
        else if (mullWinN > 0) cur.mullWinComplete = false;
      }
      acc.set(id, cur);
    }
  }
  const out: Record<string, ConstructedCardCloudStat> = {};
  for (const [id, a] of acc) {
    const entry: ConstructedCardCloudStat = {};
    if (a.drawn > 0) {
      entry.wrN = a.drawn;
      entry.wrReliable = a.drawnComplete && a.drawn >= CONSTRUCTED_MIN_CARD_SAMPLE;
      if (entry.wrReliable) entry.wr = (100 * a.drawnThenWin) / a.drawn;
    }
    if (a.drawnBeforeMulligan > 0) {
      entry.mullKeepN = a.drawnBeforeMulligan;
      entry.mullKeepReliable =
        a.mullKeepComplete && a.drawnBeforeMulligan >= CONSTRUCTED_MIN_CARD_SAMPLE;
      if (entry.mullKeepReliable) {
        entry.mullKeep = (100 * a.keptInMulligan) / a.drawnBeforeMulligan;
      }
    }
    if (a.inHandAfterMulligan > 0) {
      entry.mullWrN = a.inHandAfterMulligan;
      entry.mullWrReliable =
        a.mullWinComplete && a.inHandAfterMulligan >= CONSTRUCTED_MIN_CARD_SAMPLE;
      if (entry.mullWrReliable) {
        entry.mullWr = (100 * a.inHandAfterMulliganThenWin) / a.inHandAfterMulligan;
      }
    }
    if (entry.wrN === undefined && entry.mullKeepN === undefined && entry.mullWrN === undefined) {
      continue;
    }
    out[id] = entry;
  }
  return out;
}

export type EndpointValidator = (json: unknown) => boolean;
export interface LoadedEndpoint {
  data: unknown;
  /** true=网络结果或 TTL 内缓存；false=过期但仍可验证的回落缓存 */
  fresh: boolean;
  fetchedAt: number;
  /** 数据源声明的更新时间；缺失时不得用 fetchedAt 冒充。 */
  sourceUpdatedAt?: number;
}

/** 已有源自报时间取最早；缺报端点不否决（构筑明细通常无 lastUpdated）。 */
export function earliestSourceUpdatedAt(...times: Array<number | undefined>): number | undefined {
  let min: number | undefined;
  for (const t of times) {
    if (t != null && Number.isFinite(t) && t > 0 && (min === undefined || t < min)) min = t;
  }
  return min;
}

export function payloadSourceUpdatedAt(json: unknown): number | undefined {
  if (!json || typeof json !== 'object' || Array.isArray(json)) return undefined;
  const raw = (json as { lastUpdated?: unknown }).lastUpdated;
  let value: number;
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    value = raw > 0 && raw < 10_000_000_000 ? raw * 1000 : raw;
  } else if (typeof raw === 'string' && raw.trim()) {
    const numeric = Number(raw);
    value =
      Number.isFinite(numeric) && numeric > 0
        ? numeric < 10_000_000_000
          ? numeric * 1000
          : numeric
        : Date.parse(raw);
  } else {
    return undefined;
  }
  return Number.isFinite(value) && value > 0 ? value : undefined;
}

/*
 * 端点校验器（D-15）：只做浅层结构 + 「至少一条可用行」的短路扫描，不再整份解析两遍；
 * 判定口径与对应 parse* 一致（同样的行在 parse 里会产出条目）。
 */
export function isValidBgHeroPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const heroes = (json as { heroStats?: unknown }).heroStats;
  if (!Array.isArray(heroes)) return false;
  return heroes.some((h) => {
    if (!h || typeof h !== 'object') return false;
    const row = h as { heroCardId?: unknown; averagePosition?: unknown; dataPoints?: unknown };
    const n = finiteNonNegative(row.dataPoints);
    return (
      typeof row.heroCardId === 'string' &&
      !!row.heroCardId &&
      typeof row.averagePosition === 'number' &&
      Number.isFinite(row.averagePosition) &&
      n !== undefined &&
      n > 0
    );
  });
}

export function isValidArenaMatchPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const stats = (json as { stats?: unknown }).stats;
  if (!Array.isArray(stats)) return false;
  const ratioOk = (n: unknown, wins: unknown): boolean => {
    const denominator = finiteNonNegative(n);
    const numerator = finiteNonNegative(wins);
    return (
      denominator !== undefined &&
      denominator > 0 &&
      numerator !== undefined &&
      numerator <= denominator
    );
  };
  return stats.some((raw) => {
    const row = raw as ArenaMatchStatRow | null;
    if (!row?.cardId || !row.stats) return false;
    return (
      ratioOk(row.stats.decksWithCard, row.stats.decksWithCardThenWin) ||
      ratioOk(row.stats.drawn, row.stats.drawnThenWin)
    );
  });
}

export function parseArenaDiscoverPool(json: unknown): string[] {
  if (!json || typeof json !== 'object') return [];
  const cards = (json as { cards?: unknown }).cards;
  if (!Array.isArray(cards)) return [];
  const out: string[] = [];
  const seen = new Set<string>();
  for (const row of cards) {
    if (!row || typeof row !== 'object') continue;
    const id = (row as { cardId?: unknown }).cardId;
    if (typeof id !== 'string' || !id || id.length > 80 || seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}

export function isValidArenaDiscoverPayload(json: unknown): boolean {
  return parseArenaDiscoverPool(json).length > 0;
}

export function isValidArenaDraftPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const stats = (json as { stats?: unknown }).stats;
  if (!Array.isArray(stats)) return false;
  return stats.some((raw) => {
    if (!raw || typeof raw !== 'object') return false;
    const row = raw as ArenaDraftStatRow;
    if (typeof row.cardId !== 'string' || !row.cardId) return false;
    const buckets = row.statsByWins;
    if (!buckets || typeof buckets !== 'object') return false;
    return Object.values(buckets).some((bucket) => {
      const offered = finiteNonNegative(bucket?.offered);
      return offered !== undefined && offered > 0;
    });
  });
}

export function isValidConstructedOverviewPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const list = (json as { archetypeStats?: unknown }).archetypeStats;
  if (!Array.isArray(list)) return false;
  return list.some((a) => {
    if (!a || typeof a !== 'object') return false;
    const row = a as { name?: unknown; winrate?: unknown; totalGames?: unknown };
    const n = finiteNonNegative(row.totalGames);
    return (
      typeof row.name === 'string' &&
      !!row.name &&
      typeof row.winrate === 'number' &&
      Number.isFinite(row.winrate) &&
      n !== undefined &&
      n > 0
    );
  });
}

export function isValidConstructedDetailPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const cardsData = (json as { cardsData?: unknown }).cardsData;
  if (!Array.isArray(cardsData)) return false;
  const rows = cardsData as ConstructedCardDataRow[];
  // 任一行有 cardId 且某个 (分母, 分子) 对合法，parseConstructedCardStats 必然产出该行条目
  return rows.some((row) => {
    const pairs: [unknown, unknown][] = [
      [row.drawn, row.drawnThenWin],
      [row.drawnBeforeMulligan, row.keptInMulligan],
      [row.inHandAfterMulligan, row.inHandAfterMulliganThenWin],
    ];
    return (
      typeof row.cardId === 'string' &&
      row.cardId.length > 0 &&
      pairs.some(([denominator, numerator]) => {
        const n = finiteNonNegative(denominator);
        const wins = finiteNonNegative(numerator);
        return n !== undefined && n > 0 && wins !== undefined && wins <= n;
      })
    );
  });
}

export function isValidConstructedCardMap(
  value: unknown,
): value is Record<string, ConstructedCardCloudStat> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const entries = Object.entries(value as Record<string, unknown>);
  if (entries.length === 0) return false;
  return entries.every(([id, raw]) => {
    if (!id || !raw || typeof raw !== 'object' || Array.isArray(raw)) return false;
    const row = raw as Record<string, unknown>;
    const metrics = [
      ['wr', 'wrN', 'wrReliable'],
      ['mullKeep', 'mullKeepN', 'mullKeepReliable'],
      ['mullWr', 'mullWrN', 'mullWrReliable'],
    ] as const;
    let hasSample = false;
    for (const [valueKey, nKey, reliableKey] of metrics) {
      const metric = row[valueKey];
      const n = row[nKey];
      const reliable = row[reliableKey];
      if (n === undefined) {
        if (metric !== undefined || reliable !== undefined) return false;
        continue;
      }
      if (typeof n !== 'number' || !Number.isFinite(n) || n <= 0) return false;
      if (typeof reliable !== 'boolean') return false;
      if (reliable) {
        if (
          n < CONSTRUCTED_MIN_CARD_SAMPLE ||
          typeof metric !== 'number' ||
          !Number.isFinite(metric)
        ) {
          return false;
        }
      } else if (metric !== undefined) {
        return false;
      }
      hasSample = true;
    }
    return hasSample;
  });
}

/**
 * Firestone 公开静态统计服务（S3 gzip JSON，无需鉴权）。
 * 磁盘缓存：cacheDir/<key>.json，TTL 12h；网络失败静默回落缓存或 null。
 * 数据来源致谢：Firestone / Zero-to-Heroes。
 */
