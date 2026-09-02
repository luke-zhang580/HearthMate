import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { writeFileAtomic } from './fsSafe';
import { fetchBytesLimited, HEARTHMATE_USER_AGENT, HttpStatusError } from './fetchSafe';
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
import {
  CLOUD_CACHE_TTL_MS,
  CLOUD_STATS_RETRY_MS,
  CLOUD_DECK_REFRESH_MS,
  ARENA_MIN_WR_SAMPLE,
  ARENA_OVERLAY_LOW_DATA,
  CONSTRUCTED_MIN_CARD_SAMPLE,
  CONSTRUCTED_MIN_DETAIL_COVERAGE,
  CONSTRUCTED_FORMAT,
  isCacheFresh,
  wrapCache,
  unwrapCache,
  parseBgHeroStats,
  parseArenaCardStats,
  parseArenaClassStats,
  parseArenaDiscoverPool,
  parseConstructedArchetypes,
  parseConstructedCardStats,
  constructedMulliganSliceFrom,
  constructedDeckCardIds,
  pickConstructedSliceRows,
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
export {
  CLOUD_CACHE_TTL_MS,
  CLOUD_STATS_RETRY_MS,
  CLOUD_RETRY_MAX_MS,
  CLOUD_DECK_REFRESH_MS,
  cloudRetryBackoffMs,
  cloudStartupDelayMs,
  ARENA_MIN_WR_SAMPLE,
  ARENA_OVERLAY_LOW_DATA,
  CONSTRUCTED_MIN_CARD_SAMPLE,
  CONSTRUCTED_MIN_DETAIL_COVERAGE,
  CONSTRUCTED_FORMAT,
  isCacheFresh,
  wrapCache,
  unwrapCache,
  parseBgHeroStats,
  normalizeArenaStatContext,
  arenaEndpointSupportsContext,
  parseArenaCardStats,
  parseArenaClassStats,
  arenaClassLadderOf,
  arenaClassWinrate,
  wilsonLowerBound,
  topArenaCardsForClass,
  parseConstructedArchetypes,
  constructedMulliganSliceFrom,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  cloudRefreshAllowed,
  cloudRefreshStillCurrent,
  constructedStatsNonEmpty,
  cloudMapIfNonEmpty,
  cloudKeepIfNonEmpty,
  cloudMapSize,
  arenaCloudShouldBumpRevision,
  cloudServicePresent,
  cloudStatsShouldEnable,
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  constructedDeckCardIds,
  buildConstructedRefreshKey,
  cloudArchetypesRecord,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudRetryShouldSchedule,
  constructedDeckKeyUnchanged,
  cloudSliceFromSettings,
  resolveArenaCloudSlice,
  cloudConstructedView,
  normalizeConstructedClassKey,
  pickConstructedSliceRows,
  parseConstructedCardStats,
  payloadSourceUpdatedAt,
  earliestSourceUpdatedAt,
  parseArenaDiscoverPool,
  type BgHeroCloudStat,
  type ArenaCardCloudStat,
  type ArenaClassCloudStat,
  type ConstructedArchetypeCloudStat,
  type ArenaRefCard,
  type ArenaCardLookup,
  type ConstructedCardDataRow,
  type ConstructedCoinPlay,
  type ConstructedMulliganSlice,
  type CloudFetchSizes,
  type ConstructedSelection,
  type ConstructedCardCloudStat,
  type CloudStatsServiceOptions,
} from './cloudParse';
import {
  DEFAULT_CLOUD_ENDPOINTS,
  appendQueryIfBare,
  fillEndpointTemplate,
  type CloudEndpointsConfig,
} from './cloudEndpoints';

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

const FETCH_TIMEOUT_MS = 15_000;
/** 时钟回拨 / 快照恢复后 fetchedAt 落在未来时的容忍上限；超过视为损坏 */
const CLOCK_SKEW_MAX_MS = 7 * 24 * 60 * 60 * 1000;

export {
  CLOUD_ENDPOINTS_FILE,
  DEFAULT_CLOUD_ENDPOINTS,
  fillEndpointTemplate,
  appendQueryIfBare,
  firestonePatchesUrl,
  firestoneUrlToCloudPath,
  cloudEndpointsFromFirestonePack,
  mergeCloudEndpoints,
  loadCloudEndpointsConfig,
  type CloudEndpointsConfig,
  type CloudEndpointsLoadResult,
} from './cloudEndpoints';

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
  /** 最近一次磁盘落盘失败；内存数据仍可用，状态页可查 */
  persistFailed?: boolean;
}

/**
 * 构筑统计的统一天梯切片：原型概览与原型明细必须来自同一 format/rank/time，
 * 否则 UI 里的原型胜率与单卡 meta 会对不上（历史上 overview 用 legend-diamond、
 * 明细用 legend，两套数据混在一起）。
 */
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
    const { bgMmrSlice, bgTimeSlice, constructedRank, constructedTime } = this.slice;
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
      `constructed-archetypes-${constructedRank}-${constructedTime}`,
      `constructed-cards-agg-${constructedRank}-${constructedTime}`,
    ];
  }

  /**
   * 当前切片磁盘缓存里最老的 fetchedAt 距今多久。
   * 启动调度用最老年龄：任一端点快到期就该刷，而不是被较新缓存拖到接近 2×TTL。
   * 只读当前切片键，避免废弃切片的陈旧文件把启动延迟永远打成 0。
   */
  oldestCacheAgeMs(): number | undefined {
    try {
      if (!fs.existsSync(this.cacheDir)) return undefined;
      let oldest: number | undefined;
      for (const name of this.currentSliceCacheKeys()) {
        const env = this.readEnvelope<unknown>(name);
        if (!env) continue;
        if (oldest === undefined || env.fetchedAt < oldest) oldest = env.fetchedAt;
      }
      if (oldest === undefined) return undefined;
      return this.now() - oldest;
    } catch {
      return undefined;
    }
  }

  /**
   * 拉取并解析 JSON：先按明文解析；失败再 zlib.gunzipSync 兜底。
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
        maxBytes: 16 * 1024 * 1024,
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
        env.fetchedAt < 0
      ) {
        return null;
      }
      const now = this.now();
      if (env.fetchedAt > now) {
        // 时钟校正 / 快照恢复：系统时钟回拨后 fetchedAt 会落在未来。
        // 偏差 ≤ 7 天按年龄 0（新鲜）处理；超过 7 天视为损坏拒绝。
        if (env.fetchedAt - now > CLOCK_SKEW_MAX_MS) return null;
        return { ...env, fetchedAt: now };
      }
      return env;
    } catch {
      return null;
    }
  }

  private inferEndpointKind(name: string): CloudEndpointKind {
    if (name.startsWith('bg-hero')) return 'bgHero';
    if (name.startsWith('arena-draft')) return 'arenaDraft';
    if (name.startsWith('constructed-archetype-') || name.startsWith('constructed-cards-')) {
      return 'constructedDetail';
    }
    if (name.startsWith('constructed-')) return 'constructedOverview';
    return 'arenaCards';
  }

  /** 写缓存（带 fetchedAt）。成功 true；失败 warn（每会话每端点一次）并记 persistFailed。 */
  writeCache<T>(name: string, data: T, fetchedAt = this.now()): boolean {
    try {
      fs.mkdirSync(this.cacheDir, { recursive: true });
      const file = path.join(this.cacheDir, `${name}.json`);
      const envelope = wrapCache(data, fetchedAt);
      writeFileAtomic(file, JSON.stringify(envelope));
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
    const sourceUpdatedAt = earliestSourceUpdatedAt(
      overviewResult.sourceUpdatedAt,
      ...details.map((item) => item.sourceUpdatedAt),
    );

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
          this.constructedSourceUpdatedAt = earliestSourceUpdatedAt(
            selected.detail.sourceUpdatedAt,
            overviewResult.sourceUpdatedAt,
          );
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
