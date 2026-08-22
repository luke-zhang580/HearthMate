import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { writeFileAtomic } from './fsSafe';
import {
  fetchWithPolicy,
  HEARTHMATE_USER_AGENT,
  HttpStatusError,
  readResponseBytesLimited,
} from './fetchSafe';
import type { MetaCardStats } from './metaStats';
import {
  ARENA_TIME_SLICE,
  PATCHES_CONFIG_URL,
  arenaOverlayTimeSlice,
  parseArenaMetaPatch,
  type CloudSlice,
  defaultCloudSlice,
} from './cloudSlices';
import { stripSetPrefix } from './hs/poolRules';
import type { FirestonePack } from './firestoneExtract';

export {
  ARENA_TIME_SLICE,
  BG_MMR_SLICE,
  BG_TIME_SLICE,
  CONSTRUCTED_RANK,
  CONSTRUCTED_TIME,
  PATCHES_CONFIG_URL,
  arenaOverlayTimeSlice,
  parseArenaMetaPatch,
} from './cloudSlices';

/** 磁盘缓存有效期：12 小时 */
export const CLOUD_CACHE_TTL_MS = 12 * 60 * 60 * 1000;
/** 全失败或部分切片缺失时的短退避，而不是等下一个 12h 周期 */
export const CLOUD_STATS_RETRY_MS = 60_000;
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

const FETCH_TIMEOUT_MS = 15_000;

/* ---------- 端点配置集中 + 用户覆盖（P2-20b） ---------- */

/**
 * Firestone 公开端点统一配置。路径为模板，占位符 {mmr}/{time}/{mode}/{format}/{rank}/{id}
 * 由白名单切片值填充（值全部来自 cloudSlices 白名单或数值 id，无需转义）。
 * 上游改路径时用户可在 userData/cloud-endpoints.json 覆盖任意字段过渡，无需等发版。
 */
export interface CloudEndpointsConfig {
  base: string;
  bgHeroOverviewPath: string;
  arenaCardsPath: string;
  arenaDraftPath: string;
  arenaClassesPath: string;
  constructedOverviewPath: string;
  constructedArchetypePath: string;
  arenaDiscoverPath: string;
}

/** 用户覆盖文件名（userData 下）；协调层用 loadCloudEndpointsConfig 读取后注入服务 */
export const CLOUD_ENDPOINTS_FILE = 'cloud-endpoints.json';

export const DEFAULT_CLOUD_ENDPOINTS: Readonly<CloudEndpointsConfig> = Object.freeze({
  base: 'https://static.zerotoheroes.com/api',
  bgHeroOverviewPath: 'bgs/hero-stats/{mmr}/{time}/overview-from-hourly.gz.json',
  arenaCardsPath: 'arena/stats/cards/{mode}/{time}/{context}.gz.json',
  arenaDraftPath: 'arena/stats/draft/{mode}/{time}/{context}.gz.json',
  arenaClassesPath: 'arena/stats/classes/{mode}/{time}/overview.gz.json',
  constructedOverviewPath:
    'constructed/stats/archetypes/{format}/{rank}/{time}/overview-from-hourly.gz.json',
  constructedArchetypePath:
    'constructed/stats/archetypes/{format}/{rank}/{time}/archetype/{id}.gz.json',
  arenaDiscoverPath: 'arena/stats/discover/latest.gz.json',
});

/** 每个路径字段必须保留的占位符；缺占位符会让切片系统失效，按非法覆盖处理。 */
const ENDPOINT_PATH_PLACEHOLDERS: Record<
  Exclude<keyof CloudEndpointsConfig, 'base'>,
  readonly string[]
> = {
  bgHeroOverviewPath: ['{mmr}', '{time}'],
  arenaCardsPath: ['{mode}', '{time}'],
  arenaDraftPath: ['{mode}', '{time}'],
  arenaClassesPath: ['{mode}', '{time}'],
  constructedOverviewPath: ['{format}', '{rank}', '{time}'],
  constructedArchetypePath: ['{format}', '{rank}', '{time}', '{id}'],
  arenaDiscoverPath: [],
};

function isValidEndpointBase(v: unknown): v is string {
  if (typeof v !== 'string' || v.length === 0 || v.length > 2048) return false;
  if (v.includes('?') || v.includes('#')) return false;
  try {
    return new URL(v).protocol === 'https:';
  } catch {
    return false;
  }
}

function isValidEndpointPath(v: unknown, placeholders: readonly string[]): v is string {
  if (typeof v !== 'string' || v.length === 0 || v.length > 2048) return false;
  // eslint-disable-next-line no-control-regex
  if (/[\s\u0000-\u001f]/.test(v)) return false;
  if (v.includes('://') || v.startsWith('/') || v.includes('..')) return false;
  return placeholders.every((p) => v.includes(p));
}

export interface CloudEndpointsLoadResult {
  config: CloudEndpointsConfig;
  /** 用户文件里被采纳的字段 */
  overridden: (keyof CloudEndpointsConfig)[];
  /** 用户文件里存在但校验失败、已回退内置的字段 */
  rejected: (keyof CloudEndpointsConfig)[];
}

/**
 * 读取用户端点覆盖文件（参考 metaStats 用户文件覆盖先例：用户值优先、内置兜底）。
 * 文件缺失/损坏 → 全内置；逐字段校验：base 必须 https 且无 query/hash，
 * 路径必须相对、无空白控制符/../、且保留该字段全部占位符；非法字段回退内置。
 */
export function loadCloudEndpointsConfig(
  file: string,
  defaults: CloudEndpointsConfig = DEFAULT_CLOUD_ENDPOINTS,
): CloudEndpointsLoadResult {
  const config: CloudEndpointsConfig = { ...defaults };
  const overridden: (keyof CloudEndpointsConfig)[] = [];
  const rejected: (keyof CloudEndpointsConfig)[] = [];
  let raw: unknown;
  try {
    if (!fs.existsSync(file)) return { config, overridden, rejected };
    raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return { config, overridden, rejected };
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw))
    return { config, overridden, rejected };
  const o = raw as Record<string, unknown>;
  if (o.base !== undefined) {
    if (isValidEndpointBase(o.base)) {
      config.base = o.base;
      overridden.push('base');
    } else {
      rejected.push('base');
    }
  }
  for (const key of Object.keys(ENDPOINT_PATH_PLACEHOLDERS) as Array<
    Exclude<keyof CloudEndpointsConfig, 'base'>
  >) {
    const value = o[key];
    if (value === undefined) continue;
    if (isValidEndpointPath(value, ENDPOINT_PATH_PLACEHOLDERS[key])) {
      config[key] = value;
      overridden.push(key);
    } else {
      rejected.push(key);
    }
  }
  return { config, overridden, rejected };
}

/** 模板占位符填充；未知占位符原样保留（便于测试与排错时暴露配置问题） */
export function fillEndpointTemplate(template: string, vars: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => vars[key] ?? whole);
}

/** 解包路径已带 ?v=6 时不再追加，避免 `?v=4?v=4`。 */
export function appendQueryIfBare(url: string, query: string): string {
  if (!url || url.includes('?')) return url;
  const q = query.replace(/^\?/, '');
  return q ? `${url}?${q}` : url;
}

export function firestonePatchesUrl(pack: FirestonePack | undefined): string | undefined {
  const u = pack?.endpoints?.patches?.trim();
  return u === PATCHES_CONFIG_URL ? u : undefined;
}

const FIRESTONE_API_PREFIX = 'https://static.zerotoheroes.com/api/';

const FIRESTONE_PLACEHOLDERS: ReadonlyArray<readonly [string, string]> = [
  ['%modeFilter%', '{mode}'],
  ['%timePeriod%', '{time}'],
  ['%timeSuffix%', '{time}'],
  ['%context%', '{context}'],
  ['%mmr-folder%', '{mmr}'],
  ['%anomaly%', ''],
  ['%format%', '{format}'],
  ['%rank%', '{rank}'],
];

const FIRESTONE_ENDPOINT_FIELDS: ReadonlyArray<{
  pack: keyof NonNullable<FirestonePack['endpoints']>;
  config: Exclude<keyof CloudEndpointsConfig, 'base'>;
}> = [
  { pack: 'arenaCards', config: 'arenaCardsPath' },
  { pack: 'arenaDraft', config: 'arenaDraftPath' },
  { pack: 'arenaClasses', config: 'arenaClassesPath' },
  { pack: 'discoveryPool', config: 'arenaDiscoverPath' },
  { pack: 'bgHero', config: 'bgHeroOverviewPath' },
];

/**
 * 把本机 Firestone 解包里的绝对 URL（含 %modeFilter% / ?v=6）转成我们的相对路径模板。
 * 不认 GitHub，只认解包；占位符对不上或非 zerotoheroes CDN 则丢弃。
 */
export function firestoneUrlToCloudPath(raw: string): { base: string; path: string } | undefined {
  const url = raw.trim().replace(/[`'"]/g, '');
  if (!url.startsWith(FIRESTONE_API_PREFIX)) return undefined;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== 'https:' || parsed.hostname !== 'static.zerotoheroes.com') {
      return undefined;
    }
  } catch {
    return undefined;
  }
  let path = url.slice(FIRESTONE_API_PREFIX.length);
  for (const [from, to] of FIRESTONE_PLACEHOLDERS) path = path.split(from).join(to);
  path = path.replace(/\/{2,}/g, '/');
  if (!path || path.includes('%') || path.startsWith('/') || path.includes('..')) return undefined;
  return { base: 'https://static.zerotoheroes.com/api', path };
}

export function cloudEndpointsFromFirestonePack(pack: FirestonePack | undefined): {
  config: Partial<CloudEndpointsConfig>;
  applied: (keyof CloudEndpointsConfig)[];
} {
  const config: Partial<CloudEndpointsConfig> = {};
  const applied: (keyof CloudEndpointsConfig)[] = [];
  if (!pack?.endpoints) return { config, applied };
  for (const { pack: packKey, config: configKey } of FIRESTONE_ENDPOINT_FIELDS) {
    const raw = pack.endpoints[packKey];
    if (!raw) continue;
    const parsed = firestoneUrlToCloudPath(raw);
    if (!parsed) continue;
    if (!isValidEndpointPath(parsed.path, ENDPOINT_PATH_PLACEHOLDERS[configKey])) continue;
    config[configKey] = parsed.path;
    applied.push(configKey);
  }
  if (applied.length && isValidEndpointBase(FIRESTONE_API_PREFIX.replace(/\/+$/, ''))) {
    config.base = 'https://static.zerotoheroes.com/api';
  }
  return { config, applied };
}

export function mergeCloudEndpoints(
  defaults: CloudEndpointsConfig,
  patch: Partial<CloudEndpointsConfig>,
): CloudEndpointsConfig {
  return { ...defaults, ...patch };
}

/* ---------- 每端点结构化状态（P2-20c） ---------- */

export type CloudEndpointKind =
  'bgHero' | 'arenaCards' | 'arenaDraft' | 'constructedOverview' | 'constructedDetail';

export type CloudEndpointFailReason = 'network' | 'http' | 'invalid-payload';

/**
 * 单端点健康状态。UI/协调层据此区分"云已关 / 端点改路径 / 上游返回垃圾 / 正常"：
 * - lastSuccessTs：当前所用数据的抓取时间（新鲜网络、TTL 内缓存或 stale 回落的落盘时间）
 * - lastError：最近一次失败原因；端点恢复（拿到 TTL 内有效数据）后清空
 * - degraded：最近一次加载未能获得 TTL 内有效数据（stale 回落或彻底失败）
 */
export interface CloudEndpointStatus {
  kind: CloudEndpointKind;
  lastSuccessTs?: number;
  lastError?: { ts: number; reason: CloudEndpointFailReason; detail?: string };
  degraded: boolean;
}

/**
 * 构筑统计的统一天梯切片：原型概览与原型明细必须来自同一 format/rank/time，
 * 否则 UI 里的原型胜率与单卡 meta 会对不上（历史上 overview 用 legend-diamond、
 * 明细用 legend，两套数据混在一起）。
 */
export const CONSTRUCTED_FORMAT = 'standard';

/**
 * 战棋英雄环境统计。
 * 来源：bgs/hero-stats/.../overview-from-hourly.gz.json
 * placementDistribution: { rank, percentage }[]，percentage 已是 0–100。
 */
export interface BgHeroCloudStat {
  avgPlace: number;
  top4: number;
  top1: number;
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

interface CacheEnvelope<T> {
  fetchedAt: number;
  data: T;
}

type FetchFn = (url: string, init?: RequestInit) => Promise<Response>;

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

/** 读取并校验 TTL；过期或损坏返回 null */
export function unwrapCache<T>(raw: unknown, now: number, ttlMs = CLOUD_CACHE_TTL_MS): T | null {
  if (!raw || typeof raw !== 'object') return null;
  const env = raw as CacheEnvelope<T>;
  if (typeof env.fetchedAt !== 'number' || !isCacheFresh(env.fetchedAt, now, ttlMs)) return null;
  return env.data ?? null;
}

/**
 * 战棋英雄 JSON → Map。
 * top1/top4 = placementDistribution 中 rank===1 / rank≤4 的 percentage 之和。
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
    const n = typeof row.dataPoints === 'number' ? row.dataPoints : 0;
    if (!Number.isFinite(avgPlace)) continue;
    let top1 = 0;
    let top4 = 0;
    if (Array.isArray(row.placementDistribution)) {
      for (const p of row.placementDistribution) {
        if (!p || typeof p !== 'object') continue;
        const rank = (p as { rank?: unknown }).rank;
        const pct = (p as { percentage?: unknown }).percentage;
        if (typeof rank !== 'number' || typeof pct !== 'number') continue;
        if (rank === 1) top1 += pct;
        if (rank <= 4) top4 += pct;
      }
    }
    out.set(id, { avgPlace, top1, top4, n });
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

const ARENA_STAT_CONTEXT_SET = new Set([
  'global',
  'deathknight',
  'demonhunter',
  'druid',
  'hunter',
  'mage',
  'paladin',
  'priest',
  'rogue',
  'shaman',
  'warlock',
  'warrior',
]);

/** 非法 context 回退 global，避免拼出不存在的 URL。 */
export function normalizeArenaStatContext(value: unknown): string {
  if (typeof value !== 'string') return 'global';
  const ctx = value.toLowerCase();
  return ARENA_STAT_CONTEXT_SET.has(ctx) ? ctx : 'global';
}

export function arenaEndpointSupportsContext(path: string): boolean {
  return path.includes('{context}');
}

function arenaDraftLookupKey(cardId: string): string[] {
  const stripped = stripSetPrefix(cardId);
  return [cardId, stripped, `CORE_${stripped}`, `Core_${stripped}`, `VAN_${stripped}`];
}

function lookupDraftSample<T>(samples: Map<string, T>, cardId: string): T | undefined {
  for (const key of arenaDraftLookupKey(cardId)) {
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
        for (const key of arenaDraftLookupKey(d.cardId)) {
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
      b.wrLowerBound - a.wrLowerBound ||
      b.n - a.n ||
      b.wr - a.wr ||
      a.cardId.localeCompare(b.cardId),
  );
  return rows.slice(0, Math.max(0, limit));
}

/**
 * 构筑原型概览 → Map。
 * 实测 standard/legend-diamond/last-patch/overview-from-hourly.gz.json：
 *   archetypeStats: [{ name, winrate(0–1), totalGames, ... }]
 */
export function parseConstructedArchetypes(
  json: unknown,
): Map<string, ConstructedArchetypeCloudStat> {
  const out = new Map<string, ConstructedArchetypeCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const list = (json as { archetypeStats?: unknown }).archetypeStats;
  if (!Array.isArray(list)) return out;
  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    const row = a as { name?: unknown; winrate?: unknown; totalGames?: unknown };
    const name = typeof row.name === 'string' ? row.name : '';
    if (!name) continue;
    const wrRaw = typeof row.winrate === 'number' ? row.winrate : NaN;
    const n = typeof row.totalGames === 'number' ? row.totalGames : 0;
    if (!Number.isFinite(wrRaw)) continue;
    // API 为 0–1；统一输出 0–100（避免 0.55*100 浮点毛刺）
    const wr = wrRaw <= 1 ? Math.round(wrRaw * 10000) / 100 : wrRaw;
    out.set(name, { wr, n });
  }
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

export function cloudRefreshAllowed<T extends object>(
  enabled: boolean,
  service: T | null | undefined,
): service is T {
  return enabled && !!service;
}

export function cloudRefreshStillCurrent(
  enabled: boolean,
  generation: number,
  current: number,
): boolean {
  return enabled && generation === current;
}

export function constructedStatsNonEmpty<T extends object>(
  constructed: T | null | undefined,
): constructed is T {
  return !!constructed && Object.keys(constructed).length > 0;
}

export function cloudMapIfNonEmpty<K, V>(map: Map<K, V> | null | undefined): Map<K, V> | undefined {
  return map?.size ? map : undefined;
}

export function cloudKeepIfNonEmpty<K, V>(
  incoming: Map<K, V> | null | undefined,
  current: Map<K, V> | null,
): Map<K, V> | null {
  return cloudMapIfNonEmpty(incoming) ?? current;
}

export function cloudMapSize(map: { size: number } | null | undefined): number {
  return map?.size ?? 0;
}

export function arenaCloudShouldBumpRevision(arenaSize: number, ugSize: number): boolean {
  return arenaSize > 0 || ugSize > 0;
}

export function cloudServicePresent<T extends object>(service: T | null | undefined): service is T {
  return !!service;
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
    cloudN?: number;
    cloudAvgPlace?: number;
    cloudTop4?: number;
  }
> {
  if (!cloud?.size) return heroes;
  return heroes.map((h) => {
    const st = cloud.get(h.heroCardId);
    if (!st) return h;
    return {
      ...h,
      avgPlace: st.avgPlace,
      top4Pct: st.top4,
      cloudN: st.n,
      cloudAvgPlace: st.avgPlace,
      cloudTop4: st.top4,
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

/** 卡组 + 先后手/对阵切片变化时重解析明细；不含新 URL */
export function buildConstructedRefreshKey(
  cardIds: readonly string[],
  slice: ConstructedMulliganSlice = {},
): string {
  return `${cardIds.join('\0')}\0#slice:${slice.coinPlay ?? ''}:${slice.opponentClass ?? ''}`;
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

export function cloudRetryShouldSchedule(timerPending: boolean, enabled: boolean): boolean {
  return !timerPending && enabled;
}

export function constructedDeckKeyUnchanged(prev: string, next: string): boolean {
  return prev === next;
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
  let patch: { date: string } | null = null;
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
      const cur = acc.get(c.cardId) ?? {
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
      acc.set(c.cardId, cur);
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

type EndpointValidator = (json: unknown) => boolean;
interface LoadedEndpoint {
  data: unknown;
  /** true=网络结果或 TTL 内缓存；false=过期但仍可验证的回落缓存 */
  fresh: boolean;
  fetchedAt: number;
  /** 数据源声明的更新时间；缺失时不得用 fetchedAt 冒充。 */
  sourceUpdatedAt?: number;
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

function isValidBgHeroPayload(json: unknown): boolean {
  return [...parseBgHeroStats(json).values()].some((row) => Number.isFinite(row.n) && row.n > 0);
}

function isValidArenaMatchPayload(json: unknown): boolean {
  return [...parseArenaCardStats(json).values()].some(
    (row) =>
      (row.deckN != null && row.deckN > 0 && row.deckWr != null && Number.isFinite(row.deckWr)) ||
      (row.drawnN != null && row.drawnN > 0 && row.drawnWr != null && Number.isFinite(row.drawnWr)),
  );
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

function isValidArenaDiscoverPayload(json: unknown): boolean {
  return parseArenaDiscoverPool(json).length > 0;
}

function isValidArenaDraftPayload(json: unknown): boolean {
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

function isValidConstructedOverviewPayload(json: unknown): boolean {
  return [...parseConstructedArchetypes(json).values()].some(
    (row) => Number.isFinite(row.n) && row.n > 0,
  );
}

function isValidConstructedDetailPayload(json: unknown): boolean {
  if (!json || typeof json !== 'object') return false;
  const cardsData = (json as { cardsData?: unknown }).cardsData;
  if (!Array.isArray(cardsData)) return false;
  const rows = cardsData as ConstructedCardDataRow[];
  if (Object.keys(parseConstructedCardStats([rows])).length === 0) return false;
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

function isValidConstructedCardMap(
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
export class CloudStatsService {
  private readonly fetchFn: FetchFn;
  private readonly now: () => number;
  private readonly endpoints: CloudEndpointsConfig;
  private readonly patchesUrl: string;
  private readonly endpointInflight = new Map<string, Promise<LoadedEndpoint | null>>();
  /** 每端点健康状态；键 = 端点缓存名（含切片），值见 CloudEndpointStatus */
  private readonly endpointStatusByName = new Map<string, CloudEndpointStatus>();
  private slice: CloudSlice = defaultCloudSlice();
  /** 设置开关；false 时公开方法一律返回 null */
  enabled: boolean;
  /** 最近一次成功拉取的时间戳（任一数据集） */
  updatedAt: number | undefined;
  /** 当前构筑单卡统计实际对应的缓存/拉取时间，不受并行其它端点覆盖。 */
  constructedUpdatedAt: number | undefined;
  /** 当前构筑数据源自报更新时间；与本地抓取/缓存时间严格分离。 */
  constructedSourceUpdatedAt: number | undefined;
  /** 最近一次构筑单卡统计是当前卡组原型切片，还是跨原型聚合。 */
  constructedSelection: ConstructedSelection | undefined;

  constructor(
    private cacheDir: string,
    opts: CloudStatsServiceOptions = {},
  ) {
    this.fetchFn = opts.fetchFn ?? fetch;
    this.now = opts.now ?? (() => Date.now());
    this.enabled = opts.enabled ?? false;
    this.endpoints = opts.endpoints ?? { ...DEFAULT_CLOUD_ENDPOINTS };
    this.patchesUrl = opts.patchesUrl ?? PATCHES_CONFIG_URL;
  }

  /** 切换切片后缓存键与 URL 同步变化；调用方负责重新拉取。 */
  configureSlice(next: Partial<CloudSlice>): CloudSlice {
    this.slice = {
      constructedRank: next.constructedRank ?? this.slice.constructedRank,
      constructedTime: next.constructedTime ?? this.slice.constructedTime,
      bgMmrSlice: next.bgMmrSlice ?? this.slice.bgMmrSlice,
      bgTimeSlice: next.bgTimeSlice ?? this.slice.bgTimeSlice,
      arenaTimeSlice: next.arenaTimeSlice ?? this.slice.arenaTimeSlice ?? ARENA_TIME_SLICE,
    };
    // 旧切片键下的端点状态不再描述当前配置，一并清空
    this.endpointStatusByName.clear();
    return { ...this.slice };
  }

  currentSlice(): CloudSlice {
    return { ...this.slice };
  }

  /**
   * Firestone patches.json 里的 currentArenaMetaPatch。
   * overlay 用它的 date 判断是否改拉 past-3。
   */
  async loadArenaMetaPatch(): Promise<{ number: number; date: string } | null> {
    if (!this.enabled) return null;
    const cached = this.readCache<unknown>('arena-meta-patch');
    const cachedHit = parseArenaMetaPatch(cached);
    if (cachedHit) return cachedHit;
    const json = await this.fetchJsonGz(this.patchesUrl);
    const parsed = parseArenaMetaPatch(json);
    if (parsed && json != null) {
      this.writeCache('arena-meta-patch', json);
      return parsed;
    }
    return parseArenaMetaPatch(this.readCacheStale<unknown>('arena-meta-patch')) ?? null;
  }

  private endpointUrl(
    pathKey: Exclude<keyof CloudEndpointsConfig, 'base'>,
    vars: Record<string, string>,
  ): string {
    const base = this.endpoints.base.replace(/\/+$/, '');
    return `${base}/${fillEndpointTemplate(this.endpoints[pathKey], vars)}`;
  }

  /* ---- 每端点结构化状态（P2-20c）；接线：协调层（main.ts）把 endpointStatuses()
     随 AppState 广播给 UI 挂"数据源异常"徽标，本模块不直接依赖 Electron ---- */

  /** 全部端点状态快照（键 = 含切片的端点缓存名） */
  endpointStatuses(): Record<string, CloudEndpointStatus> {
    const out: Record<string, CloudEndpointStatus> = {};
    for (const [name, status] of this.endpointStatusByName) {
      out[name] = {
        kind: status.kind,
        degraded: status.degraded,
        ...(status.lastSuccessTs !== undefined ? { lastSuccessTs: status.lastSuccessTs } : {}),
        ...(status.lastError ? { lastError: { ...status.lastError } } : {}),
      };
    }
    return out;
  }

  /** 任一已访问端点处于降级即 true（UI 徽标的最小消费口径） */
  cloudDegraded(): boolean {
    for (const status of this.endpointStatusByName.values()) {
      if (status.degraded) return true;
    }
    return false;
  }

  private noteEndpointHealthy(name: string, kind: CloudEndpointKind, fetchedAt: number): void {
    this.endpointStatusByName.set(name, { kind, lastSuccessTs: fetchedAt, degraded: false });
  }

  private noteEndpointDegraded(
    name: string,
    kind: CloudEndpointKind,
    error: { reason: CloudEndpointFailReason; detail?: string },
    staleFetchedAt?: number,
  ): void {
    const prev = this.endpointStatusByName.get(name);
    const lastSuccessTs = staleFetchedAt ?? prev?.lastSuccessTs;
    this.endpointStatusByName.set(name, {
      kind,
      degraded: true,
      ...(lastSuccessTs !== undefined ? { lastSuccessTs } : {}),
      lastError: {
        ts: this.now(),
        reason: error.reason,
        ...(error.detail ? { detail: error.detail } : {}),
      },
    });
  }

  /**
   * 拉取并解析 JSON：先按明文解析；失败再 zlib.gunzipSync 兜底。
   * （部分 CDN 已在传输层解压，body 实为明文；也有仍带 gzip 魔数的情况。）
   * 走 fetchWithPolicy 统一超时/UA；端点级不重试——上层已有 CLOUD_STATS_RETRY_MS
   * 整轮短退避，12 个原型明细并发下端点级重试会放大对公开 CDN 的请求量。
   * 返回结构化失败原因供每端点状态 API 记录。
   */
  private async fetchJsonDetailed(
    url: string,
  ): Promise<
    { ok: true; json: unknown } | { ok: false; reason: CloudEndpointFailReason; detail?: string }
  > {
    let res: Response;
    try {
      res = await fetchWithPolicy(url, {
        fetchFn: this.fetchFn,
        timeoutMs: FETCH_TIMEOUT_MS,
        userAgent: HEARTHMATE_USER_AGENT,
        headers: { 'Accept-Encoding': 'gzip, deflate, identity' },
        maxAttempts: 1,
      });
    } catch (e) {
      if (e instanceof HttpStatusError) {
        return { ok: false, reason: 'http', detail: `HTTP ${e.status}` };
      }
      return { ok: false, reason: 'network', detail: e instanceof Error ? e.message : String(e) };
    }
    try {
      const buf = await readResponseBytesLimited(res, 16 * 1024 * 1024);
      try {
        return { ok: true, json: JSON.parse(buf.toString('utf8')) as unknown };
      } catch {
        return {
          ok: true,
          json: JSON.parse(
            zlib.gunzipSync(buf, { maxOutputLength: 64 * 1024 * 1024 }).toString('utf8'),
          ) as unknown,
        };
      }
    } catch (e) {
      return {
        ok: false,
        reason: 'invalid-payload',
        detail: e instanceof Error ? e.message : String(e),
      };
    }
  }

  /** 兼容入口：结构化失败折叠为 null */
  async fetchJsonGz(url: string): Promise<unknown | null> {
    const result = await this.fetchJsonDetailed(url);
    return result.ok ? result.json : null;
  }

  /** 读新鲜缓存；过期或不存在返回 null。命中时同步 updatedAt。 */
  readCache<T>(name: string): T | null {
    const env = this.readEnvelope<T>(name);
    if (!env || !isCacheFresh(env.fetchedAt, this.now())) return null;
    this.updatedAt = env.fetchedAt;
    return env.data;
  }

  /** 读任意缓存（含过期），供网络失败回落 */
  readCacheStale<T>(name: string): T | null {
    const env = this.readEnvelope<T>(name);
    if (!env) return null;
    this.updatedAt = env.fetchedAt;
    return env.data;
  }

  private readEnvelope<T>(name: string): CacheEnvelope<T> | null {
    try {
      const file = path.join(this.cacheDir, `${name}.json`);
      if (!fs.existsSync(file)) return null;
      const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as unknown;
      if (!raw || typeof raw !== 'object') return null;
      const env = raw as CacheEnvelope<T>;
      if (
        typeof env.fetchedAt !== 'number' ||
        !Number.isFinite(env.fetchedAt) ||
        env.fetchedAt < 0 ||
        env.fetchedAt > this.now()
      ) {
        return null;
      }
      return env;
    } catch {
      return null;
    }
  }

  /** 写缓存（带 fetchedAt） */
  writeCache<T>(name: string, data: T, fetchedAt = this.now()): void {
    try {
      fs.mkdirSync(this.cacheDir, { recursive: true });
      const file = path.join(this.cacheDir, `${name}.json`);
      const envelope = wrapCache(data, fetchedAt);
      writeFileAtomic(file, JSON.stringify(envelope));
    } catch {
      /* 磁盘失败静默 */
    }
  }

  /**
   * 缓存命中或网络拉取原始 JSON。
   * 网络结果必须先通过对应端点解析器验证才可写盘；失败只回落有效 stale，不破坏旧文件。
   */
  private async loadRawResult(
    name: string,
    url: string,
    isValid: EndpointValidator,
    kind: CloudEndpointKind,
  ): Promise<LoadedEndpoint | null> {
    const key = `${name}\0${url}`;
    const existing = this.endpointInflight.get(key);
    if (existing) return existing;
    // 延迟到 microtask 才启动实际加载，先登记 Promise，阻断 fetchFn 的同步重入。
    const pending = Promise.resolve().then(() =>
      this.loadRawResultUnshared(name, url, isValid, kind),
    );
    this.endpointInflight.set(key, pending);
    try {
      return await pending;
    } finally {
      if (this.endpointInflight.get(key) === pending) this.endpointInflight.delete(key);
    }
  }

  private async loadRawResultUnshared(
    name: string,
    url: string,
    isValid: EndpointValidator,
    kind: CloudEndpointKind,
  ): Promise<LoadedEndpoint | null> {
    const cached = this.readEnvelope<unknown>(name);
    if (cached && isCacheFresh(cached.fetchedAt, this.now()) && isValid(cached.data)) {
      this.updatedAt = cached.fetchedAt;
      this.noteEndpointHealthy(name, kind, cached.fetchedAt);
      return {
        data: cached.data,
        fresh: true,
        fetchedAt: cached.fetchedAt,
        sourceUpdatedAt: payloadSourceUpdatedAt(cached.data),
      };
    }
    const fetched = await this.fetchJsonDetailed(url);
    if (fetched.ok && isValid(fetched.json)) {
      const fetchedAt = this.now();
      this.writeCache(name, fetched.json, fetchedAt);
      this.updatedAt = fetchedAt;
      this.noteEndpointHealthy(name, kind, fetchedAt);
      return {
        data: fetched.json,
        fresh: true,
        fetchedAt,
        sourceUpdatedAt: payloadSourceUpdatedAt(fetched.json),
      };
    }
    // 传输成功但端点校验拒绝（结构漂移/空数据）与传输失败分别记因，便于区分"改路径"与"断网"。
    const failure: { reason: CloudEndpointFailReason; detail?: string } = fetched.ok
      ? { reason: 'invalid-payload', detail: 'endpoint payload rejected by validator' }
      : { reason: fetched.reason, ...(fetched.detail ? { detail: fetched.detail } : {}) };
    // 重新读取可接住同进程并发请求刚写入的有效缓存；无论新旧都再次做端点校验。
    const stale = this.readEnvelope<unknown>(name);
    if (stale && isValid(stale.data)) {
      this.updatedAt = stale.fetchedAt;
      if (isCacheFresh(stale.fetchedAt, this.now())) {
        // 并发方才写入的 TTL 内缓存：本端点实际是健康的
        this.noteEndpointHealthy(name, kind, stale.fetchedAt);
      } else {
        this.noteEndpointDegraded(name, kind, failure, stale.fetchedAt);
      }
      return {
        data: stale.data,
        fresh: false,
        fetchedAt: stale.fetchedAt,
        sourceUpdatedAt: payloadSourceUpdatedAt(stale.data),
      };
    }
    this.noteEndpointDegraded(name, kind, failure);
    return null;
  }

  private async loadRaw(
    name: string,
    url: string,
    isValid: EndpointValidator,
    kind: CloudEndpointKind,
  ): Promise<unknown | null> {
    return (await this.loadRawResult(name, url, isValid, kind))?.data ?? null;
  }

  /**
   * 战棋英雄场均 / 前四 / 冠军率（mmr-100 / last-patch）。
   * URL: /api/bgs/hero-stats/mmr-100/last-patch/overview-from-hourly.gz.json
   */
  async bgHeroStats(): Promise<Map<string, BgHeroCloudStat> | null> {
    if (!this.enabled) return null;
    const url = this.endpointUrl('bgHeroOverviewPath', {
      mmr: this.slice.bgMmrSlice,
      time: this.slice.bgTimeSlice,
    });
    const json = await this.loadRaw(
      `bg-hero-stats-${this.slice.bgMmrSlice}-${this.slice.bgTimeSlice}`,
      url,
      isValidBgHeroPayload,
      'bgHero',
    );
    if (json == null) return null;
    const map = parseBgHeroStats(json);
    return map.size ? map : null;
  }

  /**
   * 竞技场卡牌统计（modeFilter=arena-underground / arena）。
   * context=global 为全职业表；mage/hunter/... 为 Firestone 职业分表（与 overlay 同源）。
   * 用户覆盖路径若不含 {context}，非 global 请求返回 null，避免把全职业表误标成职业表。
   *
   * 时间窗切片：last-patch / current-season / past-3 / past-7 / past-20（Firestone 18.13.9）。
   * 缓存键含 mode、时间窗与 context，切换不会串缓存。
   */
  async arenaCardStats(
    mode: 'arena' | 'underground' = 'underground',
    context: string = 'global',
  ): Promise<Map<string, ArenaCardCloudStat> | null> {
    if (!this.enabled) return null;
    const ctx = normalizeArenaStatContext(context);
    if (ctx !== 'global' && !arenaEndpointSupportsContext(this.endpoints.arenaCardsPath)) {
      return null;
    }
    const modeFilter = mode === 'underground' ? 'arena-underground' : 'arena';
    const time = this.slice.arenaTimeSlice ?? ARENA_TIME_SLICE;
    const matchUrl = this.endpointUrl('arenaCardsPath', { mode: modeFilter, time, context: ctx });
    const draftUrl = this.endpointUrl('arenaDraftPath', { mode: modeFilter, time, context: ctx });
    const matchName = `arena-cards-${modeFilter}-${time}-${ctx}`;
    const draftName = `arena-draft-${modeFilter}-${time}-${ctx}`;
    const [matchJson, draftJson] = await Promise.all([
      this.loadRaw(
        matchName,
        appendQueryIfBare(matchUrl, 'v=6'),
        isValidArenaMatchPayload,
        'arenaCards',
      ),
      this.loadRaw(
        draftName,
        appendQueryIfBare(draftUrl, 'v=6'),
        isValidArenaDraftPayload,
        'arenaDraft',
      ),
    ]);
    if (matchJson == null) return null;
    const map = parseArenaCardStats(matchJson, draftJson ?? undefined);
    return map.size ? map : null;
  }

  async arenaClassStats(
    mode: 'arena' | 'underground' = 'underground',
  ): Promise<Map<string, ArenaClassCloudStat> | null> {
    if (!this.enabled) return null;
    const modeFilter = mode === 'underground' ? 'arena-underground' : 'arena';
    const time = this.slice.arenaTimeSlice ?? ARENA_TIME_SLICE;
    const url = appendQueryIfBare(
      this.endpointUrl('arenaClassesPath', { mode: modeFilter, time }),
      'v=4',
    );
    const json = await this.loadRaw(
      `arena-classes-${modeFilter}-${time}`,
      url,
      (payload) => parseArenaClassStats(payload).size > 0,
      'arenaCards',
    );
    if (json == null) return null;
    const map = parseArenaClassStats(json);
    return map.size ? map : null;
  }

  /** Firestone 竞技场发现合法池 arena/stats/discover/latest.gz.json */
  async arenaDiscoverPool(): Promise<string[] | null> {
    if (!this.enabled) return null;
    const url = this.endpointUrl('arenaDiscoverPath', {});
    const json = await this.loadRaw(
      'arena-discover-latest',
      url,
      isValidArenaDiscoverPayload,
      'arenaCards',
    );
    if (json == null) return null;
    const ids = parseArenaDiscoverPool(json);
    return ids.length ? ids : null;
  }

  /**
   * 标准构筑原型胜率（CONSTRUCTED_FORMAT/RANK/TIME，与 getConstructedCardStats 同切片）。
   * URL: /api/constructed/stats/archetypes/standard/legend-diamond/last-patch/overview-from-hourly.gz.json
   */
  async constructedArchetypes(): Promise<Map<string, ConstructedArchetypeCloudStat> | null> {
    if (!this.enabled) return null;
    const url = this.endpointUrl('constructedOverviewPath', {
      format: CONSTRUCTED_FORMAT,
      rank: this.slice.constructedRank,
      time: this.slice.constructedTime,
    });
    const json = await this.loadRaw(
      `constructed-archetypes-${this.slice.constructedRank}-${this.slice.constructedTime}`,
      url,
      isValidConstructedOverviewPayload,
      'constructedOverview',
    );
    if (json == null) return null;
    const map = parseConstructedArchetypes(json);
    return map.size ? map : null;
  }

  /**
   * 构筑卡牌 meta（可选增强）：拉取原型概览 + 场次最多的若干原型明细，加权合并 cardsData。
   * 概览与明细均取 CONSTRUCTED_FORMAT/RANK/TIME 同一切片（与 constructedArchetypes 一致，
   * 概览还复用同一缓存键避免重复拉取）。结构不可用时返回 null。
   */
  async getConstructedCardStats(
    preferredCardIds: readonly string[] = [],
    reportSelection?: (
      selection: CloudStatsService['constructedSelection'],
      timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number },
    ) => void,
    slice?: ConstructedMulliganSlice,
  ): Promise<Record<string, ConstructedCardCloudStat> | null> {
    if (!this.enabled) return null;
    this.constructedSelection = undefined;
    this.constructedUpdatedAt = undefined;
    this.constructedSourceUpdatedAt = undefined;
    reportSelection?.(undefined);
    const select = (selection: NonNullable<CloudStatsService['constructedSelection']>): void => {
      this.constructedSelection = selection;
      reportSelection?.(selection, {
        sourceUpdatedAt: this.constructedSourceUpdatedAt,
        fetchedAt: this.constructedUpdatedAt,
      });
    };
    const preferred = new Set(
      preferredCardIds.map((id) => String(id).replace(/^(CORE_|VAN_)/i, '')).filter(Boolean),
    );
    const aggKey = `constructed-cards-agg-${this.slice.constructedRank}-${this.slice.constructedTime}`;
    const aggregateEnvelope = this.readEnvelope<unknown>(aggKey);
    const aggregateData = aggregateEnvelope?.data;
    const staleAggregate =
      aggregateData && isValidConstructedCardMap(aggregateData)
        ? aggregateData
        : aggregateData &&
            typeof aggregateData === 'object' &&
            !Array.isArray(aggregateData) &&
            isValidConstructedCardMap((aggregateData as { stats?: unknown }).stats)
          ? (aggregateData as { stats: Record<string, ConstructedCardCloudStat> }).stats
          : null;
    const aggregateSourceUpdatedAt =
      aggregateData &&
      typeof aggregateData === 'object' &&
      !Array.isArray(aggregateData) &&
      typeof (aggregateData as { sourceUpdatedAt?: unknown }).sourceUpdatedAt === 'number'
        ? (aggregateData as { sourceUpdatedAt: number }).sourceUpdatedAt
        : undefined;
    const useAggregateTimes = (): void => {
      if (!aggregateEnvelope) return;
      this.updatedAt = aggregateEnvelope.fetchedAt;
      this.constructedUpdatedAt = aggregateEnvelope.fetchedAt;
      this.constructedSourceUpdatedAt = aggregateSourceUpdatedAt;
    };
    if (
      aggregateEnvelope &&
      staleAggregate &&
      isCacheFresh(aggregateEnvelope.fetchedAt, this.now()) &&
      preferred.size === 0
    ) {
      useAggregateTimes();
      select({ aggregate: true });
      return staleAggregate;
    }

    const overviewUrl = this.endpointUrl('constructedOverviewPath', {
      format: CONSTRUCTED_FORMAT,
      rank: this.slice.constructedRank,
      time: this.slice.constructedTime,
    });
    const overviewResult = await this.loadRawResult(
      `constructed-archetypes-${this.slice.constructedRank}-${this.slice.constructedTime}`,
      overviewUrl,
      isValidConstructedOverviewPayload,
      'constructedOverview',
    );
    const overview = overviewResult?.data;
    if (!overview || typeof overview !== 'object') {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
      }
      if (staleAggregate) select({ aggregate: true });
      return staleAggregate;
    }
    const list = (overview as { archetypeStats?: unknown }).archetypeStats;
    if (!Array.isArray(list) || list.length === 0) {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
      }
      if (staleAggregate) select({ aggregate: true });
      return staleAggregate;
    }

    const top = [...list]
      .filter(
        (a): a is { id: number; name?: string; totalGames?: number } =>
          !!a && typeof (a as { id?: unknown }).id === 'number',
      )
      .sort((a, b) => (b.totalGames ?? 0) - (a.totalGames ?? 0))
      .slice(0, 12);
    if (top.length === 0) {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
      }
      if (staleAggregate) select({ aggregate: true });
      return staleAggregate;
    }

    const loadedDetails = await Promise.all(
      top.map(async (a) => {
        const url = this.endpointUrl('constructedArchetypePath', {
          format: CONSTRUCTED_FORMAT,
          rank: this.slice.constructedRank,
          time: this.slice.constructedTime,
          id: String(a.id),
        });
        const loaded = await this.loadRawResult(
          `constructed-archetype-${this.slice.constructedRank}-${this.slice.constructedTime}-${a.id}`,
          url,
          isValidConstructedDetailPayload,
          'constructedDetail',
        );
        const json = loaded?.data;
        if (!json || typeof json !== 'object') return null;
        const cardsData = (json as { cardsData?: unknown }).cardsData;
        return Array.isArray(cardsData)
          ? {
              id: a.id,
              name: typeof a.name === 'string' ? a.name : String(a.id),
              rows: cardsData as ConstructedCardDataRow[],
              coinPlayInfo: (json as { coinPlayInfo?: unknown }).coinPlayInfo,
              matchupInfo: (json as { matchupInfo?: unknown }).matchupInfo,
              fresh: loaded!.fresh,
              fetchedAt: loaded!.fetchedAt,
              sourceUpdatedAt: loaded!.sourceUpdatedAt,
            }
          : null;
      }),
    );
    const details = loadedDetails.filter(
      (
        item,
      ): item is {
        id: number;
        name: string;
        rows: ConstructedCardDataRow[];
        coinPlayInfo: unknown;
        matchupInfo: unknown;
        fresh: boolean;
        fetchedAt: number;
        sourceUpdatedAt: number | undefined;
      } => item !== null,
    );
    const coverage = details.length / top.length;
    const freshCoverage = details.filter((item) => item.fresh).length / top.length;
    const fetchedAt = Math.min(overviewResult.fetchedAt, ...details.map((item) => item.fetchedAt));
    const sourceTimes = [
      overviewResult.sourceUpdatedAt,
      ...details.map((item) => item.sourceUpdatedAt),
    ];
    const completeSourceTimes = sourceTimes.filter(
      (value): value is number => value != null && Number.isFinite(value),
    );
    const sourceUpdatedAt =
      completeSourceTimes.length === sourceTimes.length
        ? Math.min(...completeSourceTimes)
        : undefined;

    if (coverage < CONSTRUCTED_MIN_DETAIL_COVERAGE) {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
      }
      if (staleAggregate) select({ aggregate: true });
      return staleAggregate;
    }
    if (preferred.size > 0) {
      const ranked = details
        .map((detail) => {
          const seen = new Set<string>();
          let matchedCards = 0;
          for (const row of detail.rows) {
            const id = row.cardId?.replace(/^(CORE_|VAN_)/i, '');
            if (!id || seen.has(id)) continue;
            seen.add(id);
            if (preferred.has(id)) matchedCards++;
          }
          return { detail, matchedCards };
        })
        .sort((a, b) => b.matchedCards - a.matchedCards);
      const selected = ranked[0];
      const runnerUp = ranked[1];
      const minMatch = Math.max(5, Math.ceil(preferred.size * 0.5));
      if (
        selected &&
        selected.matchedCards >= minMatch &&
        selected.matchedCards >= (runnerUp?.matchedCards ?? 0) + 2
      ) {
        const picked = pickConstructedSliceRows(
          {
            cardsData: selected.detail.rows,
            coinPlayInfo: selected.detail.coinPlayInfo,
            matchupInfo: selected.detail.matchupInfo,
          },
          slice,
        );
        let selectedMap = parseConstructedCardStats([picked.rows]);
        let applied = picked.applied;
        if (
          !isValidConstructedCardMap(selectedMap) &&
          (applied.coinPlay || applied.opponentClass)
        ) {
          selectedMap = parseConstructedCardStats([selected.detail.rows]);
          applied = {};
        }
        if (selected.detail.fresh && isValidConstructedCardMap(selectedMap)) {
          this.constructedUpdatedAt = selected.detail.fetchedAt;
          this.constructedSourceUpdatedAt = selected.detail.sourceUpdatedAt;
          select({
            aggregate: false,
            archetypeId: selected.detail.id,
            archetypeName: selected.detail.name,
            matchedCards: selected.matchedCards,
            ...(applied.coinPlay ? { coinPlay: applied.coinPlay } : {}),
            ...(applied.opponentClass ? { opponentClass: applied.opponentClass } : {}),
          });
          return selectedMap;
        }
      }
    }
    const map = parseConstructedCardStats(details.map((item) => item.rows));
    if (!isValidConstructedCardMap(map)) {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
      }
      if (staleAggregate) select({ aggregate: true });
      return staleAggregate;
    }
    // stale 明细可用于只读回落，但不得把旧数据重新盖章成“刚更新”的聚合缓存。
    if (!overviewResult?.fresh || freshCoverage < CONSTRUCTED_MIN_DETAIL_COVERAGE) {
      if (aggregateEnvelope && staleAggregate) {
        useAggregateTimes();
        select({ aggregate: true });
        return staleAggregate;
      }
      this.constructedUpdatedAt = fetchedAt;
      this.constructedSourceUpdatedAt = sourceUpdatedAt;
      select({ aggregate: true });
      return map;
    }
    this.writeCache(aggKey, { stats: map, sourceUpdatedAt }, fetchedAt);
    this.updatedAt = fetchedAt;
    this.constructedUpdatedAt = fetchedAt;
    this.constructedSourceUpdatedAt = sourceUpdatedAt;
    select({ aggregate: true });
    return map;
  }
}
