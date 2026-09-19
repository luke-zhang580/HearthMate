import * as fs from 'node:fs';
import * as path from 'node:path';
import { writeFileAtomicAsync } from './fsSafe';
import {
  fetchBytesLimited,
  HEARTHMATE_USER_AGENT,
  HttpStatusError,
  parseMaybeGzJson,
} from './fetchSafe';
import { stripSetPrefix } from '../shared/cardId.js';
import {
  ARENA_TIME_SLICE,
  PATCHES_CONFIG_URL,
  parseArenaMetaPatch,
  parseConstructedMetaPatch,
  type MetaPatchInfo,
  type CloudSlice,
  defaultCloudSlice,
} from './cloudSlices';
import {
  CLOUD_CACHE_TTL_MS,
  CONSTRUCTED_MIN_DETAIL_COVERAGE,
  CONSTRUCTED_FORMAT,
  isCacheFresh,
  wrapCache,
  parseBgHeroStats,
  parseArenaCardStats,
  parseArenaClassStats,
  parseArenaDiscoverPool,
  parseConstructedArchetypes,
  parseConstructedCardStats,
  pickConstructedSliceRows,
  mergeConstructedSliceFallback,
  selectConstructedArchetypesToLoad,
  constructedCacheSliceKey,
  payloadSourceUpdatedAt,
  earliestSourceUpdatedAt,
  isValidBgHeroPayload,
  isValidArenaMatchPayload,
  isValidArenaDiscoverPayload,
  isValidArenaDraftPayload,
  isValidConstructedOverviewPayload,
  isValidConstructedDetailPayload,
  isValidConstructedCardMap,
  type BgHeroCloudStat,
  type ArenaCardCloudStat,
  type ConstructedCardDataRow,
  type ConstructedCardCloudStat,
  type ConstructedSelection,
  type CloudStatsServiceOptions,
  type FetchFn,
  type LoadedEndpoint,
  type EndpointValidator,
  type CacheEnvelope,
  type ArenaClassCloudStat,
  type ConstructedArchetypeCloudStat,
  type ConstructedMulliganSlice,
  normalizeArenaStatContext,
  arenaEndpointSupportsContext,
} from './cloudParse';
/**
 * 兼容再导出桶（收敛后）：**只保留生产代码实际跨模块用到的符号**。
 * 此前连同只有测试用的 25 个解析/端点内部函数一起再导出，桶越滚越大，
 * 谁在用什么完全看不出来。测试请直接 import 源模块（cloudParse / cloudEndpoints / cloudSlices），
 * 新增符号也不要图省事往这里加——生产代码跨模块要用了再加。
 */
export {
  CLOUD_CACHE_TTL_MS,
  CLOUD_DECK_REFRESH_MS,
  cloudRetryBackoffMs,
  cloudStartupDelayMs,
  ARENA_MIN_WR_SAMPLE,
  ARENA_OVERLAY_LOW_DATA,
  arenaClassLadderOf,
  arenaClassWinrate,
  wilsonLowerBound,
  topArenaCardsForClass,
  constructedMulliganSliceFrom,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  cloudMapIfNonEmpty,
  cloudMapSize,
  cloudStatsShouldEnable,
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  constructedDeckCardIds,
  constructedCloudFormat,
  buildConstructedRefreshKey,
  constructedRefreshIdentityKey,
  cloudArchetypesRecord,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudSliceFromSettings,
  resolveArenaCloudSlice,
  cloudConstructedView,
  type BgHeroCloudStat,
  type ArenaCardCloudStat,
  type ArenaClassCloudStat,
  type ConstructedArchetypeCloudStat,
  type ConstructedMulliganSlice,
} from './cloudParse';
import {
  DEFAULT_CLOUD_ENDPOINTS,
  appendQueryIfBare,
  fillEndpointTemplate,
  type CloudEndpointsConfig,
} from './cloudEndpoints';

const FETCH_TIMEOUT_MS = 15_000;
/** 时钟回拨 / 快照恢复后 fetchedAt 落在未来时的容忍上限；超过视为损坏 */
const CLOCK_SKEW_MAX_MS = 7 * 24 * 60 * 60 * 1000;
/** 单端点响应上限（实测最大明细 ≈ 3 MB；16 MB 留余量） */
const RESPONSE_MAX_BYTES = 16 * 1024 * 1024;
const GUNZIP_MAX_BYTES = 64 * 1024 * 1024;
/** cloud-cache/ 清理阈值（D-07）：mtime 超过 14×TTL（7 天）的缓存文件视为废弃（切片切换、原型轮换遗留） */
export const CLOUD_CACHE_PRUNE_AGE_MS = 14 * CLOUD_CACHE_TTL_MS;
/** 只读信封头部即可拿到 fetchedAt（wrapCache 固定把它写在最前），无需整份 JSON.parse */
const ENVELOPE_HEAD_BYTES = 64;
const ENVELOPE_HEAD_RE = /^\s*\{\s*"fetchedAt"\s*:\s*(-?\d+(?:\.\d+)?)/;

export {
  CLOUD_ENDPOINTS_FILE,
  DEFAULT_CLOUD_ENDPOINTS,
  cloudEndpointsFromFirestonePack,
  mergeCloudEndpoints,
  loadCloudEndpointsConfig,
} from './cloudEndpoints';

/* ---------- 每端点结构化状态（P2-20c） ---------- */

type CloudEndpointKind =
  | 'bgHero'
  | 'arenaCards'
  | 'arenaDraft'
  /** patches.json 配置端点：既不是卡表也不是榜单，单列一类，出问题时一眼看出是配置面 */
  | 'arenaMetaPatch'
  | 'constructedOverview'
  | 'constructedDetail'
  /** 未登记的缓存键：分类不得再悄悄冒充 arenaCards */
  | 'unknown';

type CloudEndpointFailReason = 'network' | 'http' | 'invalid-payload';

/**
 * 单端点健康状态。UI/协调层据此区分"云已关 / 端点改路径 / 上游返回垃圾 / 正常"：
 * - lastSuccessTs：当前所用数据的抓取时间（新鲜网络、TTL 内缓存或 stale 回落的落盘时间）
 * - lastError：最近一次失败原因；端点恢复（拿到 TTL 内有效数据）后清空
 * - degraded：最近一次加载未能获得 TTL 内有效数据（stale 回落或彻底失败）
 */
interface CloudEndpointStatus {
  kind: CloudEndpointKind;
  lastSuccessTs?: number;
  lastError?: { ts: number; reason: CloudEndpointFailReason; detail?: string };
  degraded: boolean;
  /** 最近一次磁盘落盘失败；内存数据仍可用，状态页可查 */
  persistFailed?: boolean;
}

/**
 * 构筑统计的统一天梯切片：原型概览与原型明细必须来自同一 format/rank/time，
 * 否则 UI 里的原型胜率与单卡 meta 会对不上（历史上 overview 用 legend-diamond、
 * 明细用 legend，两套数据混在一起）。
 */
/** 单个原型的卡牌明细抓取结果（getConstructedCardStats 用） */
interface ConstructedArchetypeDetail {
  id: number;
  name: string;
  rows: ConstructedCardDataRow[];
  coinPlayInfo: unknown;
  matchupInfo: unknown;
  fresh: boolean;
  fetchedAt: number;
  sourceUpdatedAt: number | undefined;
}

/**
 * 聚合缓存正文解码：兼容旧格式（正文即卡牌表）与新格式（{ stats, sourceUpdatedAt }）。
 * 无效正文 → stats 为 null（调用方视为「无可回落的聚合」）。
 */
function decodeConstructedAggregate(aggregateData: unknown): {
  stats: Record<string, ConstructedCardCloudStat> | null;
  sourceUpdatedAt: number | undefined;
} {
  const stats =
    aggregateData && isValidConstructedCardMap(aggregateData)
      ? aggregateData
      : aggregateData &&
          typeof aggregateData === 'object' &&
          !Array.isArray(aggregateData) &&
          isValidConstructedCardMap((aggregateData as { stats?: unknown }).stats)
        ? (aggregateData as { stats: Record<string, ConstructedCardCloudStat> }).stats
        : null;
  const sourceUpdatedAt =
    aggregateData &&
    typeof aggregateData === 'object' &&
    !Array.isArray(aggregateData) &&
    typeof (aggregateData as { sourceUpdatedAt?: unknown }).sourceUpdatedAt === 'number'
      ? (aggregateData as { sourceUpdatedAt: number }).sourceUpdatedAt
      : undefined;
  return { stats, sourceUpdatedAt };
}

/**
 * 当前卡组最像哪个原型：按命中卡数排序，命中 ≥ max(5, 卡组卡数一半) 且领先第二名 ≥ 2 才算可信；
 * 否则返回 null（调用方回落全原型聚合）。
 */
function pickPreferredConstructedArchetype(
  details: readonly ConstructedArchetypeDetail[],
  preferred: ReadonlySet<string>,
): { detail: ConstructedArchetypeDetail; matchedCards: number } | null {
  const ranked = details
    .map((detail) => {
      const seen = new Set<string>();
      let matchedCards = 0;
      for (const row of detail.rows) {
        const id = row.cardId ? stripSetPrefix(row.cardId) : undefined;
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
    return selected;
  }
  return null;
}

/** getConstructedCardStats 的在途条目（P2-7）：promise + 所有等待方的 selection 回调 */
interface ConstructedInflightEntry {
  promise: Promise<Record<string, ConstructedCardCloudStat> | null>;
  reporters: ((
    selection: ConstructedSelection | undefined,
    timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number },
  ) => void)[];
  /** 该轮已上报过的最后一次选择结果；中途加入的复用方据此补发 */
  reported:
    | {
        selection: ConstructedSelection | undefined;
        timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number };
      }
    | undefined;
}

export class CloudStatsService {
  private readonly fetchFn: FetchFn;
  private readonly now: () => number;
  private readonly endpoints: CloudEndpointsConfig;
  private readonly patchesUrl: string;
  private readonly endpointInflight = new Map<string, Promise<LoadedEndpoint | null>>();
  /** 每端点健康状态；键 = 端点缓存名（含切片），值见 CloudEndpointStatus */
  private readonly endpointStatusByName = new Map<string, CloudEndpointStatus>();
  /** 本会话已 warn 过写盘失败的端点，避免刷屏 */
  private readonly persistFailedWarned = new Set<string>();
  private slice: CloudSlice = defaultCloudSlice();
  /** 设置开关；false 时公开方法一律返回 null */
  enabled: boolean;
  /**
   * 最近一次「新鲜」数据的时间戳（网络成功或 TTL 内缓存命中，任一数据集），只 Math.max 累进（D-04）；
   * stale 回落不再倒退它，而是写 staleUpdatedAt。
   */
  updatedAt: number | undefined;
  /** 最近一次 stale 回落所用缓存的落盘时间；与 updatedAt 严格分离 */
  staleUpdatedAt: number | undefined;
  /** getConstructedCardStats 调用代际：只有最新一次调用可提交实例字段（D-23） */
  private constructedGeneration = 0;
  private readonly constructedInflight = new Map<string, ConstructedInflightEntry>();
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
      constructedFormat:
        next.constructedFormat ?? this.slice.constructedFormat ?? CONSTRUCTED_FORMAT,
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
  async loadArenaMetaPatch(): Promise<MetaPatchInfo | null> {
    return this.loadMetaPatch(parseArenaMetaPatch);
  }

  /** patches.json 里的 currentConstructedMetaPatch（含 version），供原型库过期判定（D12） */
  async loadConstructedMetaPatch(): Promise<MetaPatchInfo | null> {
    return this.loadMetaPatch(parseConstructedMetaPatch);
  }

  /** 两个补丁字段读同一份 patches.json，缓存键沿用历史名 `arena-meta-patch` */
  private async loadMetaPatch(
    parse: (json: unknown) => MetaPatchInfo | undefined,
  ): Promise<MetaPatchInfo | null> {
    if (!this.enabled) return null;
    const cached = await this.readCache<unknown>('arena-meta-patch');
    const cachedHit = parse(cached);
    if (cachedHit) return cachedHit;
    const json = await this.fetchJsonGz(this.patchesUrl);
    const parsed = parse(json);
    if (parsed && json != null) {
      await this.writeCache('arena-meta-patch', json);
      return parsed;
    }
    return parse(await this.readCacheStale<unknown>('arena-meta-patch')) ?? null;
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
        ...(status.persistFailed ? { persistFailed: true } : {}),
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
    const persistFailed = this.endpointStatusByName.get(name)?.persistFailed;
    this.endpointStatusByName.set(name, {
      kind,
      lastSuccessTs: fetchedAt,
      degraded: false,
      ...(persistFailed ? { persistFailed: true } : {}),
    });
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
      ...(prev?.persistFailed ? { persistFailed: true } : {}),
    });
  }

  /**
   * 当前切片实际会用到的端点缓存键（与 configureSlice / loadRaw 的 key 规则一致）。
   * 不含动态原型明细 id：那些键只有拉过 overview 才知道，启动年龄只看切片级键。
   */
  private currentSliceCacheKeys(): string[] {
    const time = this.slice.arenaTimeSlice ?? ARENA_TIME_SLICE;
    const { bgMmrSlice, bgTimeSlice } = this.slice;
    const constructedSlice = this.constructedCacheSlice();
    return [
      'arena-meta-patch',
      `bg-hero-stats-${bgMmrSlice}-${bgTimeSlice}`,
      `arena-cards-arena-${time}-global`,
      `arena-cards-arena-underground-${time}-global`,
      `arena-draft-arena-${time}-global`,
      `arena-draft-arena-underground-${time}-global`,
      `arena-classes-arena-${time}`,
      `arena-classes-arena-underground-${time}`,
      'arena-discover-latest',
      `constructed-archetypes-${constructedSlice}`,
      `constructed-cards-agg-${constructedSlice}`,
    ];
  }

  private constructedFormat(): string {
    return this.slice.constructedFormat === 'wild' ? 'wild' : CONSTRUCTED_FORMAT;
  }

  private constructedCacheSlice(): string {
    return constructedCacheSliceKey(
      this.constructedFormat(),
      this.slice.constructedRank,
      this.slice.constructedTime,
    );
  }

  /**
   * 当前切片磁盘缓存里最老的 fetchedAt 距今多久。
   * 启动调度用最老年龄：任一端点快到期就该刷，而不是被较新缓存拖到接近 2×TTL。
   * 只读当前切片键，避免废弃切片的陈旧文件把启动延迟永远打成 0。
   * 异步且只读文件头（D-16）：不再为拿一个时间戳把每个多 MB 缓存整份解析。
   */
  async oldestCacheAgeMs(): Promise<number | undefined> {
    try {
      let oldest: number | undefined;
      for (const name of this.currentSliceCacheKeys()) {
        const fetchedAt = await this.readEnvelopeFetchedAt(name);
        if (fetchedAt === undefined) continue;
        if (oldest === undefined || fetchedAt < oldest) oldest = fetchedAt;
      }
      if (oldest === undefined) return undefined;
      return this.now() - oldest;
    } catch {
      return undefined;
    }
  }

  /** 时钟回拨容忍：未来 ≤7 天按「刚抓取」，更远视为损坏 */
  private clampFetchedAt(fetchedAt: number): number | undefined {
    if (!Number.isFinite(fetchedAt) || fetchedAt < 0) return undefined;
    const now = this.now();
    if (fetchedAt > now) return fetchedAt - now > CLOCK_SKEW_MAX_MS ? undefined : now;
    return fetchedAt;
  }

  private async readEnvelopeFetchedAt(name: string): Promise<number | undefined> {
    const file = path.join(this.cacheDir, `${name}.json`);
    let handle: fs.promises.FileHandle;
    try {
      handle = await fs.promises.open(file, 'r');
    } catch {
      return undefined;
    }
    try {
      const head = Buffer.alloc(ENVELOPE_HEAD_BYTES);
      const { bytesRead } = await handle.read(head, 0, ENVELOPE_HEAD_BYTES, 0);
      const m = ENVELOPE_HEAD_RE.exec(head.subarray(0, bytesRead).toString('utf8'));
      if (m) return this.clampFetchedAt(Number(m[1]));
    } catch {
      /* 头部读不出就退回整份解析 */
    } finally {
      await handle.close();
    }
    return (await this.readEnvelope<unknown>(name))?.fetchedAt;
  }

  /**
   * 清理废弃缓存文件（D-07）：cloud-cache/ 按动态原型 id 与切片命名，切换切片 / 原型轮换后
   * 旧文件永不再读；mtime（文件系统墙钟）超过 maxAgeMs 的 *.json 删除。返回删除的文件名；失败静默。
   */
  async pruneCache(maxAgeMs = CLOUD_CACHE_PRUNE_AGE_MS, nowMs = Date.now()): Promise<string[]> {
    const removed: string[] = [];
    let names: string[];
    try {
      names = await fs.promises.readdir(this.cacheDir);
    } catch {
      return removed;
    }
    // mtime 是文件系统墙钟；与注入的逻辑时钟 now() 不同源，故这里不用 this.now()
    const now = nowMs;
    for (const name of names) {
      if (!name.endsWith('.json')) continue;
      const file = path.join(this.cacheDir, name);
      try {
        const stat = await fs.promises.stat(file);
        if (!stat.isFile() || now - stat.mtimeMs <= maxAgeMs) continue;
        await fs.promises.unlink(file);
        removed.push(name);
      } catch {
        /* 删不掉就留着 */
      }
    }
    return removed;
  }

  /**
   * 拉取并解析 JSON：先按明文解析；失败再异步 gunzip 兜底（parseMaybeGzJson）。
   * （部分 CDN 已在传输层解压，body 实为明文；也有仍带 gzip 魔数的情况。）
   * 走 fetchBytesLimited：超时罩住 fetch+读体；端点级不重试——上层已有
   * CLOUD_STATS_RETRY_MS 整轮退避，12 个原型明细并发下端点级重试会放大对公开 CDN 的请求量。
   * 返回结构化失败原因供每端点状态 API 记录。
   */
  private async fetchJsonDetailed(
    url: string,
  ): Promise<
    { ok: true; json: unknown } | { ok: false; reason: CloudEndpointFailReason; detail?: string }
  > {
    let buf: Buffer;
    try {
      buf = await fetchBytesLimited(url, {
        fetchFn: this.fetchFn,
        timeoutMs: FETCH_TIMEOUT_MS,
        userAgent: HEARTHMATE_USER_AGENT,
        headers: { 'Accept-Encoding': 'gzip, deflate, identity' },
        maxAttempts: 1,
        maxBytes: RESPONSE_MAX_BYTES,
      });
    } catch (e) {
      if (e instanceof HttpStatusError) {
        return { ok: false, reason: 'http', detail: `HTTP ${e.status}` };
      }
      if (e instanceof Error && e.message.startsWith('response too large')) {
        return { ok: false, reason: 'invalid-payload', detail: e.message };
      }
      return { ok: false, reason: 'network', detail: e instanceof Error ? e.message : String(e) };
    }
    try {
      return { ok: true, json: await parseMaybeGzJson(buf, GUNZIP_MAX_BYTES) };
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

  /** 新鲜数据时间只累进（D-04）：7 端点并发完成顺序不再决定 UI 显示的「更新时间」 */
  private noteFresh(fetchedAt: number): void {
    this.updatedAt = this.updatedAt === undefined ? fetchedAt : Math.max(this.updatedAt, fetchedAt);
  }

  private noteStale(fetchedAt: number): void {
    this.staleUpdatedAt =
      this.staleUpdatedAt === undefined ? fetchedAt : Math.max(this.staleUpdatedAt, fetchedAt);
  }

  /** 读新鲜缓存；过期或不存在返回 null。命中时累进 updatedAt。 */
  async readCache<T>(name: string): Promise<T | null> {
    const env = await this.readEnvelope<T>(name);
    if (!env || !isCacheFresh(env.fetchedAt, this.now())) return null;
    this.noteFresh(env.fetchedAt);
    return env.data;
  }

  /** 读任意缓存（含过期），供网络失败回落；记入 staleUpdatedAt 而不倒退 updatedAt */
  async readCacheStale<T>(name: string): Promise<T | null> {
    const env = await this.readEnvelope<T>(name);
    if (!env) return null;
    if (isCacheFresh(env.fetchedAt, this.now())) this.noteFresh(env.fetchedAt);
    else this.noteStale(env.fetchedAt);
    return env.data;
  }

  private async readEnvelope<T>(name: string): Promise<CacheEnvelope<T> | null> {
    try {
      const file = path.join(this.cacheDir, `${name}.json`);
      const raw = JSON.parse(await fs.promises.readFile(file, 'utf8')) as unknown;
      if (!raw || typeof raw !== 'object') return null;
      const env = raw as CacheEnvelope<T>;
      if (typeof env.fetchedAt !== 'number') return null;
      const fetchedAt = this.clampFetchedAt(env.fetchedAt);
      if (fetchedAt === undefined) return null;
      return fetchedAt === env.fetchedAt ? env : { ...env, fetchedAt };
    } catch {
      return null;
    }
  }

  /**
   * 由缓存键反推端点类别（只在「还没有显式类别就先写盘失败」的路径上用到）。
   *
   * 修正三处错分：
   * - `arena-meta-patch` 是 patches.json 配置端点，此前落进兜底的 arenaCards；
   * - `constructed-cards-agg-<slice>` 是合并后的聚合件（overview 级），此前被
   *   `constructed-cards-` 前缀吃成 constructedDetail；
   * - `constructed-archetypes-<slice>` 此前只是靠「archetypes- 第 11 个字符不是 -」
   *   这种巧合躲开明细分支，改为显式判定；
   * - 兜底不再一律 arenaCards：认不出的键返回 unknown，免得状态页把陌生端点的故障
   *   记到竞技场卡表头上。
   */
  private inferEndpointKind(name: string): CloudEndpointKind {
    if (name.startsWith('bg-hero')) return 'bgHero';
    if (name === 'arena-meta-patch') return 'arenaMetaPatch';
    if (name.startsWith('arena-draft')) return 'arenaDraft';
    if (name.startsWith('arena-')) return 'arenaCards';
    if (name.startsWith('constructed-archetypes-')) return 'constructedOverview';
    if (name.startsWith('constructed-cards-agg-')) return 'constructedOverview';
    if (name.startsWith('constructed-archetype-') || name.startsWith('constructed-cards-')) {
      return 'constructedDetail';
    }
    if (name.startsWith('constructed-')) return 'constructedOverview';
    return 'unknown';
  }

  /** 写缓存（带 fetchedAt，异步原子写）。成功 true；失败 warn（每会话每端点一次）并记 persistFailed。 */
  async writeCache<T>(name: string, data: T, fetchedAt = this.now()): Promise<boolean> {
    try {
      const file = path.join(this.cacheDir, `${name}.json`);
      const envelope = wrapCache(data, fetchedAt);
      await writeFileAtomicAsync(file, JSON.stringify(envelope));
      const prev = this.endpointStatusByName.get(name);
      if (prev?.persistFailed) {
        this.endpointStatusByName.set(name, {
          kind: prev.kind,
          degraded: prev.degraded,
          ...(prev.lastSuccessTs !== undefined ? { lastSuccessTs: prev.lastSuccessTs } : {}),
          ...(prev.lastError ? { lastError: { ...prev.lastError } } : {}),
        });
      }
      return true;
    } catch (err) {
      if (!this.persistFailedWarned.has(name)) {
        this.persistFailedWarned.add(name);
        console.warn(
          '[cloud] cache persist failed',
          name,
          err instanceof Error ? err.message : err,
        );
      }
      const prev = this.endpointStatusByName.get(name);
      this.endpointStatusByName.set(name, {
        kind: prev?.kind ?? this.inferEndpointKind(name),
        degraded: prev?.degraded ?? false,
        persistFailed: true,
        ...(prev?.lastSuccessTs !== undefined ? { lastSuccessTs: prev.lastSuccessTs } : {}),
        ...(prev?.lastError ? { lastError: { ...prev.lastError } } : {}),
      });
      return false;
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
    const cached = await this.readEnvelope<unknown>(name);
    if (cached && isCacheFresh(cached.fetchedAt, this.now()) && isValid(cached.data)) {
      this.noteFresh(cached.fetchedAt);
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
      await this.writeCache(name, fetched.json, fetchedAt);
      this.noteFresh(fetchedAt);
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
    const stale = await this.readEnvelope<unknown>(name);
    if (stale && isValid(stale.data)) {
      if (isCacheFresh(stale.fetchedAt, this.now())) {
        // 并发方才写入的 TTL 内缓存：本端点实际是健康的
        this.noteFresh(stale.fetchedAt);
        this.noteEndpointHealthy(name, kind, stale.fetchedAt);
      } else {
        // stale 回落：不倒退 updatedAt（D-04）
        this.noteStale(stale.fetchedAt);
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
   * 构筑原型胜率（当前 format/RANK/TIME，与 getConstructedCardStats 同切片）。
   * URL: /api/constructed/stats/archetypes/{format}/legend-diamond/last-patch/overview-from-hourly.gz.json
   */
  async constructedArchetypes(): Promise<Map<string, ConstructedArchetypeCloudStat> | null> {
    if (!this.enabled) return null;
    const url = this.endpointUrl('constructedOverviewPath', {
      format: this.constructedFormat(),
      rank: this.slice.constructedRank,
      time: this.slice.constructedTime,
    });
    const json = await this.loadRaw(
      `constructed-archetypes-${this.constructedCacheSlice()}`,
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
   * 概览与明细均取当前 format/RANK/TIME 同一切片（与 constructedArchetypes 一致，
   * 概览还复用同一缓存键避免重复拉取）。结构不可用时返回 null。
   */
  /** 并发抓取前 N 个原型的卡牌明细；抓不到或形状不对的原型丢弃（覆盖率由调用方判定）。 */
  private async loadConstructedArchetypeDetails(
    top: readonly { id: number; name?: string }[],
  ): Promise<ConstructedArchetypeDetail[]> {
    const loadedDetails = await Promise.all(
      top.map(async (a) => {
        const url = this.endpointUrl('constructedArchetypePath', {
          format: this.constructedFormat(),
          rank: this.slice.constructedRank,
          time: this.slice.constructedTime,
          id: String(a.id),
        });
        const loaded = await this.loadRawResult(
          `constructed-archetype-${this.constructedCacheSlice()}-${a.id}`,
          url,
          isValidConstructedDetailPayload,
          'constructedDetail',
        );
        const json = loaded?.data;
        if (!json || typeof json !== 'object') return null;
        const cardsData = (json as { cardsData?: unknown }).cardsData;
        // 逐行过滤成 object，再断言（D-34：此前整份 as ConstructedCardDataRow[] 未做任何校验）
        return Array.isArray(cardsData)
          ? {
              id: a.id,
              name: typeof a.name === 'string' ? a.name : String(a.id),
              rows: cardsData.filter(
                (row): row is ConstructedCardDataRow =>
                  !!row && typeof row === 'object' && !Array.isArray(row),
              ),
              coinPlayInfo: (json as { coinPlayInfo?: unknown }).coinPlayInfo,
              matchupInfo: (json as { matchupInfo?: unknown }).matchupInfo,
              fresh: loaded!.fresh,
              fetchedAt: loaded!.fetchedAt,
              sourceUpdatedAt: loaded!.sourceUpdatedAt,
            }
          : null;
      }),
    );
    return loadedDetails.filter((item): item is ConstructedArchetypeDetail => item !== null);
  }

  /**
   * 方法级 single-flight + 代际提交（D-23）：同参数在途调用直接复用；不同参数各自拉取，
   * 但只有最新一次调用可以写 constructedSelection / constructedUpdatedAt 等实例字段，
   * 500 ms 卡组刷新定时器与手动刷新交错时 UI 不会拿到错配的时间戳。
   */
  async getConstructedCardStats(
    preferredCardIds: readonly string[] = [],
    reportSelection?: (
      selection: CloudStatsService['constructedSelection'],
      timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number },
    ) => void,
    slice?: ConstructedMulliganSlice,
    heroClass?: string,
  ): Promise<Record<string, ConstructedCardCloudStat> | null> {
    if (!this.enabled) return null;
    const key = [
      this.constructedFormat(),
      this.slice.constructedRank,
      this.slice.constructedTime,
      [...preferredCardIds].sort().join(','),
      slice?.coinPlay ?? '',
      slice?.opponentClass ?? '',
      heroClass ?? '',
    ].join('\0');
    // P2-7：去重判断必须**先于**抬代际与清实例字段。反过来的话，被去重的第二个调用
    // 会把代际抬到 N+1，让正在跑的那一轮 current() 恒 false——commit()/select() 于是
    // 一个实例字段都不写，constructedSelection / constructedUpdatedAt 整轮停在 undefined。
    const existing = this.constructedInflight.get(key);
    if (existing) {
      if (reportSelection) {
        // 复用方也要拿到选择结果：登记进在途那一轮的回调表；已上报过的先补发一次。
        existing.reporters.push(reportSelection);
        if (existing.reported) {
          reportSelection(existing.reported.selection, existing.reported.timestamps);
        } else {
          reportSelection(undefined);
        }
      }
      return existing.promise;
    }
    const generation = ++this.constructedGeneration;
    this.constructedSelection = undefined;
    this.constructedUpdatedAt = undefined;
    this.constructedSourceUpdatedAt = undefined;
    reportSelection?.(undefined);
    const entry: ConstructedInflightEntry = {
      promise: undefined as unknown as Promise<Record<string, ConstructedCardCloudStat> | null>,
      reporters: reportSelection ? [reportSelection] : [],
      reported: undefined,
    };
    const notify = (
      selection: CloudStatsService['constructedSelection'],
      timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number },
    ): void => {
      entry.reported = { selection, timestamps };
      // 回调可能在遍历期间再登记（新的复用方）：先快照一份再逐个调用
      for (const report of [...entry.reporters]) report(selection, timestamps);
    };
    const pending = this.getConstructedCardStatsUnshared(
      generation,
      preferredCardIds,
      notify,
      slice,
      heroClass,
    );
    entry.promise = pending;
    this.constructedInflight.set(key, entry);
    try {
      return await pending;
    } finally {
      if (this.constructedInflight.get(key) === entry) this.constructedInflight.delete(key);
    }
  }

  private async getConstructedCardStatsUnshared(
    generation: number,
    preferredCardIds: readonly string[],
    reportSelection:
      | ((
          selection: CloudStatsService['constructedSelection'],
          timestamps?: { sourceUpdatedAt?: number; fetchedAt?: number },
        ) => void)
      | undefined,
    slice: ConstructedMulliganSlice | undefined,
    heroClass?: string,
  ): Promise<Record<string, ConstructedCardCloudStat> | null> {
    const current = (): boolean => generation === this.constructedGeneration;
    // 过期代际只返回结果、不写实例字段
    const commit = (fields: {
      updatedAt?: number;
      constructedUpdatedAt?: number;
      constructedSourceUpdatedAt?: number;
    }): void => {
      if (!current()) return;
      if (fields.updatedAt !== undefined) this.noteFresh(fields.updatedAt);
      this.constructedUpdatedAt = fields.constructedUpdatedAt;
      this.constructedSourceUpdatedAt = fields.constructedSourceUpdatedAt;
    };
    let localUpdatedAt: number | undefined;
    let localSourceUpdatedAt: number | undefined;
    const select = (selection: NonNullable<CloudStatsService['constructedSelection']>): void => {
      if (current()) this.constructedSelection = selection;
      reportSelection?.(selection, {
        sourceUpdatedAt: localSourceUpdatedAt,
        fetchedAt: localUpdatedAt,
      });
    };
    const preferred = new Set(
      preferredCardIds.map((id) => stripSetPrefix(String(id))).filter(Boolean),
    );
    const aggKey = `constructed-cards-agg-${this.constructedCacheSlice()}`;
    const aggregateEnvelope = await this.readEnvelope<unknown>(aggKey);
    const { stats: staleAggregate, sourceUpdatedAt: aggregateSourceUpdatedAt } =
      decodeConstructedAggregate(aggregateEnvelope?.data);
    const useAggregateTimes = (): void => {
      if (!aggregateEnvelope) return;
      localUpdatedAt = aggregateEnvelope.fetchedAt;
      localSourceUpdatedAt = aggregateSourceUpdatedAt;
      const fresh = isCacheFresh(aggregateEnvelope.fetchedAt, this.now());
      if (!fresh && current()) this.noteStale(aggregateEnvelope.fetchedAt);
      commit({
        ...(fresh ? { updatedAt: aggregateEnvelope.fetchedAt } : {}),
        constructedUpdatedAt: aggregateEnvelope.fetchedAt,
        constructedSourceUpdatedAt: aggregateSourceUpdatedAt,
      });
    };
    // 概览 / 明细任一环节不可用时的统一回落：有旧聚合就沿用其时间戳并按聚合口径上报。
    const fallbackToAggregate = () => {
      if (staleAggregate) {
        useAggregateTimes();
        select({ aggregate: true });
      }
      return staleAggregate;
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
      format: this.constructedFormat(),
      rank: this.slice.constructedRank,
      time: this.slice.constructedTime,
    });
    const overviewResult = await this.loadRawResult(
      `constructed-archetypes-${this.constructedCacheSlice()}`,
      overviewUrl,
      isValidConstructedOverviewPayload,
      'constructedOverview',
    );
    const overview = overviewResult?.data;
    if (!overview || typeof overview !== 'object') return fallbackToAggregate();
    const list = (overview as { archetypeStats?: unknown }).archetypeStats;
    if (!Array.isArray(list) || list.length === 0) return fallbackToAggregate();

    const loadPlan = selectConstructedArchetypesToLoad(list, heroClass);
    const top = loadPlan.hot;
    if (top.length === 0) return fallbackToAggregate();
    const hotIds = new Set(top.map((a) => a.id));

    const details = await this.loadConstructedArchetypeDetails(loadPlan.all);
    const hotDetails = details.filter((item) => hotIds.has(item.id));
    const coverage = hotDetails.length / top.length;
    // 早退判断先做：覆盖率不足时下面两个时间戳的归并是白算的（D-34）
    if (coverage < CONSTRUCTED_MIN_DETAIL_COVERAGE) return fallbackToAggregate();
    const freshCoverage = hotDetails.filter((item) => item.fresh).length / top.length;
    const fetchedAt = Math.min(
      overviewResult.fetchedAt,
      ...hotDetails.map((item) => item.fetchedAt),
    );
    const sourceUpdatedAt = earliestSourceUpdatedAt(
      overviewResult.sourceUpdatedAt,
      ...hotDetails.map((item) => item.sourceUpdatedAt),
    );

    if (preferred.size > 0) {
      const selected = pickPreferredConstructedArchetype(details, preferred);
      if (selected) {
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
        } else if (
          isValidConstructedCardMap(selectedMap) &&
          (applied.coinPlay || applied.opponentClass)
        ) {
          const unslicedMap = parseConstructedCardStats([selected.detail.rows]);
          if (isValidConstructedCardMap(unslicedMap)) {
            selectedMap = mergeConstructedSliceFallback(selectedMap, unslicedMap);
          }
        }
        if (selected.detail.fresh && isValidConstructedCardMap(selectedMap)) {
          localUpdatedAt = selected.detail.fetchedAt;
          localSourceUpdatedAt = earliestSourceUpdatedAt(
            selected.detail.sourceUpdatedAt,
            overviewResult.sourceUpdatedAt,
          );
          commit({
            constructedUpdatedAt: localUpdatedAt,
            constructedSourceUpdatedAt: localSourceUpdatedAt,
          });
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
      // 未命中单一原型：用热门+本职业明细合并供留牌查询。
      // 聚合缓存仍只写热门 12（键里没有职业维度）；本轮返回值用 combined。
      const combined = parseConstructedCardStats(details.map((item) => item.rows));
      if (isValidConstructedCardMap(combined)) {
        const hotMap = parseConstructedCardStats(hotDetails.map((item) => item.rows));
        if (
          overviewResult.fresh &&
          freshCoverage >= CONSTRUCTED_MIN_DETAIL_COVERAGE &&
          isValidConstructedCardMap(hotMap)
        ) {
          await this.writeCache(aggKey, { stats: hotMap, sourceUpdatedAt }, fetchedAt);
        }
        localUpdatedAt = fetchedAt;
        localSourceUpdatedAt = sourceUpdatedAt;
        commit({
          constructedUpdatedAt: fetchedAt,
          constructedSourceUpdatedAt: sourceUpdatedAt,
        });
        select({ aggregate: true });
        return combined;
      }
    }
    const map = parseConstructedCardStats(hotDetails.map((item) => item.rows));
    if (!isValidConstructedCardMap(map)) return fallbackToAggregate();
    // stale 明细可用于只读回落，但不得把旧数据重新盖章成“刚更新”的聚合缓存。
    if (!overviewResult?.fresh || freshCoverage < CONSTRUCTED_MIN_DETAIL_COVERAGE) {
      if (staleAggregate) return fallbackToAggregate();
      localUpdatedAt = fetchedAt;
      localSourceUpdatedAt = sourceUpdatedAt;
      commit({ constructedUpdatedAt: fetchedAt, constructedSourceUpdatedAt: sourceUpdatedAt });
      select({ aggregate: true });
      return map;
    }
    await this.writeCache(aggKey, { stats: map, sourceUpdatedAt }, fetchedAt);
    localUpdatedAt = fetchedAt;
    localSourceUpdatedAt = sourceUpdatedAt;
    commit({
      updatedAt: fetchedAt,
      constructedUpdatedAt: fetchedAt,
      constructedSourceUpdatedAt: sourceUpdatedAt,
    });
    select({ aggregate: true });
    return map;
  }
}
