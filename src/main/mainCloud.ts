/**
 * 云统计编排：BG 英雄 / 竞技场 / 构筑原型拉取、重试、竞技场选秀 offer。
 */
import type { AppContext } from './mainContext';
import type { ArenaOfferVM } from './arenaPickScore';
import type { DeckVM } from './types';
import type { ArenaCardCloudStat, ConstructedMulliganSlice } from './cloudStats';
import {
  CloudStatsService,
  CLOUD_CACHE_TTL_MS,
  CLOUD_DECK_REFRESH_MS,
  cloudRetryBackoffMs,
  cloudStartupDelayMs,
  constructedDeckCardIds,
  constructedMulliganSliceFrom,
  constructedCloudFormat,
  buildConstructedRefreshKey,
  constructedRefreshIdentityKey,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  cloudMapIfNonEmpty,
  cloudMapSize,
  cloudSliceFromSettings,
  resolveArenaCloudSlice,
} from './cloudStats';
import { arenaPatchDateMs } from './arenaSeason';
import { arenaHeroCardClass, arenaClassContext, resolveArenaLiveOffer } from './arenaPickScore';
import { buildArenaOfferFrom } from './arenaLive';
import {
  BG_LEADERBOARD_REGIONS,
  fetchBgLeaderboardRegion,
  mergeBgLeaderboardRows,
} from './bgLeaderboard';
import { fetchJsonLimited, HEARTHMATE_USER_AGENT } from './fetchSafe';
import {
  instancePresent,
  hasActiveTimer,
  timerShouldUnref,
  serviceWorkStillWanted,
  generationStillCurrent,
} from './overlayPolicy';

export interface MainCloudHost {
  ctx: AppContext;
  broadcast(): void;
  bundledDataFiles(fileName: string): string[];
}

let host: MainCloudHost;
/** 连续全失败次数；成功刷新归零，stopCloudStats 也必须清掉以免禁用后再开沿用旧退避。 */
let cloudStatsRetryFailCount = 0;

export function initMainCloud(h: MainCloudHost): void {
  host = h;
}

function resetCloudStatsRetryBackoff(): void {
  cloudStatsRetryFailCount = 0;
}

/** 任一地区成功解析后的刷新间隔 */
export const BG_LEADERBOARD_REFRESH_MS = 30 * 60 * 1000;
/** 全失败后的短退避，避免把失败锁死成 30 分钟 */
export const BG_LEADERBOARD_RETRY_MS = 2 * 60 * 1000;
/** 最近一次全失败时刻；成功后清零。独立于 ctx.bgLeaderboardFetchedAt（成功时间戳）。 */
let bgLeaderboardFailedAt = 0;

export function resetBgLeaderboardBackoff(): void {
  bgLeaderboardFailedAt = 0;
}

export function bgLeaderboardRefreshBlocked(
  now: number,
  successAt: number,
  failedAt: number,
): boolean {
  if (successAt > 0 && now - successAt < BG_LEADERBOARD_REFRESH_MS) return true;
  return failedAt > 0 && now - failedAt < BG_LEADERBOARD_RETRY_MS;
}

export async function refreshBgLeaderboard(now = Date.now()): Promise<void> {
  if (bgLeaderboardRefreshBlocked(now, host.ctx.bgLeaderboardFetchedAt, bgLeaderboardFailedAt)) {
    return;
  }
  try {
    // B-23：各区并行、区内顺序翻页（最多 BG_LEADERBOARD_MAX_PAGES 页，不足一页即停），含 CN 区
    const regions = await Promise.allSettled(
      BG_LEADERBOARD_REGIONS.map((region) =>
        fetchBgLeaderboardRegion(region, (url) =>
          fetchJsonLimited(url, {
            maxBytes: 512_000,
            timeoutMs: 8000,
            userAgent: HEARTHMATE_USER_AGENT,
          }),
        ),
      ),
    );
    let rejected = 0;
    const pages = [];
    for (const region of regions) {
      if (region.status !== 'fulfilled' || !region.value) {
        rejected += 1;
        continue;
      }
      pages.push(region.value);
    }
    // 合并按归一昵称去重（B-03）；返回新数组，lookupOppMmr 的索引按数组身份缓存
    const merged = mergeBgLeaderboardRows(pages);
    if (merged.length) {
      host.ctx.bgLeaderboardFetchedAt = now;
      host.ctx.bgLeaderboardRows = merged;
      bgLeaderboardFailedAt = 0;
      host.broadcast();
      return;
    }
    bgLeaderboardFailedAt = now;
    console.warn(
      `[cloud] bg leaderboard: all ${regions.length} regions failed` +
        (rejected ? ` (${rejected} rejected)` : ''),
    );
  } catch (err) {
    bgLeaderboardFailedAt = now;
    console.warn('[cloud] bg leaderboard failed', err instanceof Error ? err.message : err);
  }
}

/** 停止云统计定时器并清空内存态 */
export function stopCloudStats(): void {
  resetCloudStatsRetryBackoff();
  host.ctx.cloudRefreshGeneration++;
  if (hasActiveTimer(host.ctx.cloudStartupTimer)) {
    clearTimeout(host.ctx.cloudStartupTimer);
    host.ctx.cloudStartupTimer = null;
  }
  if (hasActiveTimer(host.ctx.cloudRefreshTimer)) {
    clearInterval(host.ctx.cloudRefreshTimer);
    host.ctx.cloudRefreshTimer = null;
  }
  if (hasActiveTimer(host.ctx.cloudDeckRefreshTimer)) {
    clearTimeout(host.ctx.cloudDeckRefreshTimer);
    host.ctx.cloudDeckRefreshTimer = null;
  }
  host.ctx.cloudBgHeroes = null;
  host.ctx.cloudArenaCards = null;
  host.ctx.cloudArenaUgCards = null;
  host.ctx.cloudArenaClassNormal = new Map();
  host.ctx.cloudArenaClassUg = new Map();
  host.ctx.cloudArenaClassOverviewNormal = null;
  host.ctx.cloudArenaClassOverviewUg = null;
  host.ctx.arenaClassFetchKey = null;
  host.ctx.cloudArchetypes = null;
  host.ctx.cloudConstructedLoaded = false;
  host.ctx.cloudConstructedFormat = 'standard';
  host.ctx.cloudConstructedSelection = undefined;
  host.ctx.cloudConstructedDeckKey = '';
  host.ctx.cloudStatsUpdatedAt = undefined;
  host.ctx.cloudStatsFetchedAt = undefined;
  host.ctx.cloudStatsStaleAt = undefined;
}

export function scheduleCloudStatsRetry(): void {
  if (hasActiveTimer(host.ctx.cloudStartupTimer) || !host.ctx.settings.all.cloudStatsEnabled) {
    return;
  }
  const delay = cloudRetryBackoffMs(cloudStatsRetryFailCount);
  cloudStatsRetryFailCount += 1;
  host.ctx.cloudStartupTimer = setTimeout(() => {
    host.ctx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, delay);
  if (timerShouldUnref(host.ctx.cloudStartupTimer)) host.ctx.cloudStartupTimer.unref();
}

export function constructedMulliganSlice(): ConstructedMulliganSlice {
  if (!instancePresent(host.ctx.tracker)) return {};
  return constructedMulliganSliceFrom(
    host.ctx.tracker.gameVM().coinPlay,
    host.ctx.tracker.oppVM().klass,
  );
}

function currentConstructedCloudFormat(): ReturnType<typeof constructedCloudFormat> {
  if (!instancePresent(host.ctx.tracker)) return constructedCloudFormat();
  const game = host.ctx.tracker.gameVM();
  return constructedCloudFormat(game.inGame, game.gameType, game.formatType);
}

function currentConstructedHeroClass(): string {
  if (!instancePresent(host.ctx.tracker)) return '';
  const fromGame = host.ctx.tracker.gameVM().myClass;
  if (fromGame) return fromGame;
  const heroDbf = host.ctx.tracker.deckVM()?.heroDbf;
  if (heroDbf == null) return '';
  return host.ctx.cardsDb.getByDbf(heroDbf)?.cardClass ?? '';
}

export function scheduleConstructedDeckRefresh(deck: DeckVM | null): void {
  if (!host.ctx.settings.all.cloudStatsEnabled || !host.ctx.cloudStats) return;
  const key = buildConstructedRefreshKey(
    constructedDeckCardIds(deck?.cards),
    constructedMulliganSlice(),
    currentConstructedCloudFormat(),
    currentConstructedHeroClass(),
  );
  if (host.ctx.cloudConstructedDeckKey === key) return;
  // 卡组 / 环境变化立刻作废旧异步请求；500ms 仅合并新请求。
  // 切片段（先后手 / 对阵）变化保留旧云数据，避免换牌一开始把留牌率打成「无统计」。
  // 牌表 / 格式 / 职业变了才作废，否则刷新失败会永久展示上一套卡组的原型。
  const prevKey = host.ctx.cloudConstructedDeckKey;
  if (prevKey && constructedRefreshIdentityKey(prevKey) !== constructedRefreshIdentityKey(key)) {
    host.ctx.cloudConstructedLoaded = false;
    host.ctx.cloudConstructedSelection = undefined;
    host.ctx.cloudStatsUpdatedAt = undefined;
    host.ctx.cloudStatsFetchedAt = undefined;
    host.ctx.cloudStatsStaleAt = undefined;
    reloadLocalMetaStats();
  }
  host.ctx.cloudRefreshGeneration++;
  host.ctx.cloudConstructedDeckKey = key;
  if (hasActiveTimer(host.ctx.cloudDeckRefreshTimer)) clearTimeout(host.ctx.cloudDeckRefreshTimer);
  host.ctx.cloudDeckRefreshTimer = setTimeout(() => {
    host.ctx.cloudDeckRefreshTimer = null;
    if (serviceWorkStillWanted(host.ctx.isQuitting, host.ctx.settings.all.cloudStatsEnabled))
      void refreshCloudStats();
  }, CLOUD_DECK_REFRESH_MS);
  if (timerShouldUnref(host.ctx.cloudDeckRefreshTimer)) host.ctx.cloudDeckRefreshTimer.unref();
}

/** 拉取并注入 BG / 竞技场 / 原型云统计 */
export async function refreshCloudStats(): Promise<void> {
  if (!host.ctx.settings.all.cloudStatsEnabled || !host.ctx.cloudStats) return;
  const generation = ++host.ctx.cloudRefreshGeneration;
  host.ctx.cloudStats.enabled = true;
  // 每次 await 之后重查：期间设置关闭或新一代刷新启动，本轮结果一律丢弃。
  const refreshStillCurrent = (): boolean =>
    host.ctx.settings.all.cloudStatsEnabled && generation === host.ctx.cloudRefreshGeneration;
  try {
    const currentDeck = instancePresent(host.ctx.tracker) ? host.ctx.tracker.deckVM() : null;
    const preferredCardIds = constructedDeckCardIds(currentDeck?.cards);
    const mulliganSlice = constructedMulliganSlice();
    const constructedFormat = currentConstructedCloudFormat();
    const constructedHeroClass = currentConstructedHeroClass();
    host.ctx.cloudConstructedFormat = constructedFormat;
    host.ctx.cloudConstructedDeckKey = buildConstructedRefreshKey(
      preferredCardIds,
      mulliganSlice,
      constructedFormat,
      constructedHeroClass,
    );
    let constructedSelection: CloudStatsService['constructedSelection'];
    let constructedSourceUpdatedAt: number | undefined;
    let constructedFetchedAt: number | undefined;
    const svc = host.ctx.cloudStats;
    svc.configureSlice({
      ...(await resolveArenaCloudSlice(host.ctx.settings.all, async () => {
        const p = await svc.loadArenaMetaPatch();
        // D12：上游补丁号此前拿到就扔，只留日期；留下来才能和 archetypes.json 的 patch 比对
        if (p?.number != null && p.number !== host.ctx.upstreamPatchNumber) {
          host.ctx.upstreamPatchNumber = p.number;
        }
        const ms = arenaPatchDateMs(p?.date, Date.now());
        if (ms != null && ms !== host.ctx.arenaPatchStartMs) {
          host.ctx.arenaPatchStartMs = ms;
          host.ctx.arenaRevision++;
        }
        return p;
      })),
      constructedFormat,
    });
    const [bg, arena, arenaUg, archetypes, arenaClass, arenaClassUg, arenaDiscover] =
      await Promise.all([
        svc.bgHeroStats(),
        svc.arenaCardStats('arena'),
        svc.arenaCardStats('underground'),
        svc.constructedArchetypes(),
        svc.arenaClassStats('arena'),
        svc.arenaClassStats('underground'),
        svc.arenaDiscoverPool(),
      ]);
    if (!refreshStillCurrent()) return;
    // overview 已由 constructedArchetypes 写入缓存；复用它，避免冷缓存并发请求两次同一端点。
    const constructed = await host.ctx.cloudStats.getConstructedCardStats(
      preferredCardIds,
      (selection, timestamps) => {
        constructedSelection = selection;
        constructedSourceUpdatedAt = timestamps?.sourceUpdatedAt;
        constructedFetchedAt = timestamps?.fetchedAt;
      },
      mulliganSlice,
      constructedHeroClass,
    );
    if (!refreshStillCurrent()) return;
    const hasConstructed = !!constructed && Object.keys(constructed).length > 0;
    const sizes = {
      bg: cloudMapSize(bg),
      arena: cloudMapSize(arena),
      arenaUg: cloudMapSize(arenaUg),
      archetypes: cloudMapSize(archetypes),
      constructed: hasConstructed,
    };
    if (!cloudFetchHasAny(sizes)) {
      // 全失败不得伪报“刚更新”；指数退避重试，而不是等待下一个 12h 周期。
      scheduleCloudStatsRetry();
      host.broadcast();
      return;
    }
    host.ctx.cloudBgHeroes = cloudMapIfNonEmpty(bg) ?? host.ctx.cloudBgHeroes;
    host.ctx.cloudArenaCards = cloudMapIfNonEmpty(arena) ?? host.ctx.cloudArenaCards;
    host.ctx.cloudArenaUgCards = cloudMapIfNonEmpty(arenaUg) ?? host.ctx.cloudArenaUgCards;
    if (arenaClass?.size) host.ctx.cloudArenaClassOverviewNormal = arenaClass;
    if (arenaClassUg?.size) host.ctx.cloudArenaClassOverviewUg = arenaClassUg;
    if (arenaDiscover?.length) {
      host.ctx.tracker?.setArenaDiscoverIds(arenaDiscover);
      // 竞技场赛季系列由这份发现池反推（L5）：轮换当天即生效，不必等仓库改 ARENA_SETS_36_0。
      // 命中太少 / 系列数离谱时 applyArenaDiscoverPool 自己回落常量并计 diag，这里只管刷新版本号。
      if (host.ctx.cardsDb.applyArenaDiscoverPool(arenaDiscover)) host.ctx.arenaRevision++;
    }
    host.ctx.cloudArenaClassNormal = new Map();
    host.ctx.cloudArenaClassUg = new Map();
    host.ctx.arenaClassFetchKey = null;
    if (cloudMapSize(arena) > 0 || cloudMapSize(arenaUg) > 0) host.ctx.arenaRevision++;
    void ensureArenaClassStats(currentArenaHeroClass());
    host.ctx.cloudArchetypes = cloudMapIfNonEmpty(archetypes) ?? host.ctx.cloudArchetypes;
    if (hasConstructed) {
      // 仅有有效新数据时重载本地再合并；部分网络失败保留上次有效 meta。
      reloadLocalMetaStats();
      host.ctx.metaStats.mergeExternal(constructed);
      host.ctx.metaStatsHasCloud = true;
      host.ctx.metaStatsRevision++;
      host.ctx.cloudConstructedLoaded = true;
      host.ctx.cloudConstructedSelection = constructedSelection;
    }
    // 源自报与本地抓取时刻分开：前者可缺，后者只记**真正抓到新鲜数据**的时刻。
    host.ctx.cloudStatsUpdatedAt = constructedSourceUpdatedAt;
    // D-04：updatedAt 只在新鲜路径累进。此前这里 `?? svc.staleUpdatedAt` 把「过期缓存的落盘
    // 时间」当成抓取时间填进来，状态页会拿一份几天前的缓存显示「更新于 …」——正是
    // shared/types.ts 上 cloudStatsFetchedAt 注释明令禁止的「用 stale 时间冒充抓取时间」。
    // 全部 stale 回落时 fetchedAt 保持缺省，改由 cloudStatsStaleAt 如实交代缓存时间；
    // 该路径 cloudDegraded() 同时为真，UI 已有「数据源异常」口径可依。
    host.ctx.cloudStatsFetchedAt = constructedFetchedAt ?? svc.updatedAt;
    host.ctx.cloudStatsStaleAt = svc.staleUpdatedAt;
    if (cloudFetchIncomplete(sizes)) {
      // 部分切片仍缺：继续累计失败次数走指数退避。此处不得归零，
      // 否则单个端点持续 404 时每轮都被重置回 60s，退避形同虚设。
      scheduleCloudStatsRetry();
    } else {
      resetCloudStatsRetryBackoff();
    }
    host.broadcast();
  } catch (err) {
    if (!generationStillCurrent(generation, host.ctx.cloudRefreshGeneration)) return;
    console.warn('[cloud] refresh failed', err instanceof Error ? err.message : err);
    scheduleCloudStatsRetry();
    host.broadcast();
  }
}

/**
 * 设置开关驱动：按磁盘缓存年龄 TTL 感知首刷，刷完再进入固定 12h；关闭则清空。
 */
export function syncCloudStats(): void {
  stopCloudStats();
  const svc = host.ctx.cloudStats;
  if (!svc) return;
  svc.configureSlice(cloudSliceFromSettings(host.ctx.settings.all));
  if (!host.ctx.settings.all.cloudStatsEnabled) {
    svc.enabled = false;
    // 关闭时恢复纯本地 meta
    if (instancePresent(host.ctx.metaStats)) reloadLocalMetaStats();
    host.broadcast();
    return;
  }
  svc.enabled = true;
  const generation = host.ctx.cloudRefreshGeneration;
  // 缓存年龄异步读文件头（D-16）；期间设置又变（stopCloudStats 递增代际）则放弃本次调度
  void (async () => {
    void svc.pruneCache();
    const age = await svc.oldestCacheAgeMs();
    if (generation !== host.ctx.cloudRefreshGeneration || host.ctx.isQuitting) return;
    if (hasActiveTimer(host.ctx.cloudStartupTimer)) return;
    // 按最老缓存年龄等到 TTL 到期再首刷；刷完才进入固定 12h，避免启动时缓存已近过期却再饿一整段 TTL。
    host.ctx.cloudStartupTimer = setTimeout(() => {
      host.ctx.cloudStartupTimer = null;
      void refreshCloudStats().finally(() => {
        if (!host.ctx.settings.all.cloudStatsEnabled || !host.ctx.cloudStats) return;
        if (hasActiveTimer(host.ctx.cloudRefreshTimer)) return;
        host.ctx.cloudRefreshTimer = setInterval(() => {
          void refreshCloudStats();
        }, CLOUD_CACHE_TTL_MS);
      });
    }, cloudStartupDelayMs(age));
    if (timerShouldUnref(host.ctx.cloudStartupTimer)) host.ctx.cloudStartupTimer.unref();
  })();
}

export function arenaStatMaps(): {
  normal: {
    global: Map<string, ArenaCardCloudStat> | null;
    byClass: Map<string, Map<string, ArenaCardCloudStat>>;
  };
  underground: {
    global: Map<string, ArenaCardCloudStat> | null;
    byClass: Map<string, Map<string, ArenaCardCloudStat>>;
  };
} {
  return {
    normal: { global: host.ctx.cloudArenaCards, byClass: host.ctx.cloudArenaClassNormal },
    underground: { global: host.ctx.cloudArenaUgCards, byClass: host.ctx.cloudArenaClassUg },
  };
}

/**
 * 恢复纯本地 meta（M-26）：只有合并过云数据时才需要重读 meta-stats.json；
 * 没合并过则内存里就是纯本地，跳过这次同步读盘。改动后抬 metaStatsRevision 供 buildState 记忆化失效。
 */
function reloadLocalMetaStats(): void {
  if (!host.ctx.metaStatsHasCloud) return;
  host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'), {
    demoMode: host.ctx.settings.all.metaDemoMode,
  });
  host.ctx.metaStatsHasCloud = false;
  host.ctx.metaStatsRevision++;
}

export function currentArenaHeroClass(run = host.ctx.arenaStore?.current()): string | undefined {
  return arenaHeroCardClass(run?.heroCardId, (id) => host.ctx.cardsDb.get(id)?.cardClass);
}

export async function ensureArenaClassStats(heroClass?: string): Promise<void> {
  const ctx = arenaClassContext(heroClass);
  if (!ctx || !host.ctx.cloudStats || !host.ctx.settings.all.cloudStatsEnabled) return;
  // P2-9：两张表分属普通 / 地下两个模式，arenaCardStats 半成功（一个 200 一个 404）是常规路径。
  // 原来用 `||` 判「已有数据就别再拉」，于是任一模式先成功就永久阻塞另一模式在整个 TTL 周期内重试。
  // 改为按模式各判各的，只补拉真正缺的那一个（已有的不重复打网）。
  const needNormal = !host.ctx.cloudArenaClassNormal.has(ctx);
  const needUnderground = !host.ctx.cloudArenaClassUg.has(ctx);
  if (!needNormal && !needUnderground) return;
  const slice = host.ctx.cloudStats.currentSlice().arenaTimeSlice ?? 'last-patch';
  const key = `${ctx}@${slice}`;
  if (host.ctx.arenaClassFetchKey === key) return;
  host.ctx.arenaClassFetchKey = key;
  try {
    const [normal, underground] = await Promise.all([
      needNormal ? host.ctx.cloudStats.arenaCardStats('arena', ctx) : null,
      needUnderground ? host.ctx.cloudStats.arenaCardStats('underground', ctx) : null,
    ]);
    if (normal?.size) host.ctx.cloudArenaClassNormal.set(ctx, normal);
    if (underground?.size) host.ctx.cloudArenaClassUg.set(ctx, underground);
    if ((normal?.size ?? 0) > 0 || (underground?.size ?? 0) > 0) {
      host.ctx.arenaRevision++;
      host.broadcast();
    }
  } catch {
    /* 职业表失败保持 global，不打断选秀 */
  } finally {
    if (host.ctx.arenaClassFetchKey === key) host.ctx.arenaClassFetchKey = null;
  }
}

/**
 * 纯计算：不再在这里发云请求（M-12）。职业云表缺失时的拉取由 main.ts flushState 触发
 * （ensureArenaClassStats(currentArenaHeroClass())），buildState 调用栈里没有网络副作用。
 */
export function buildArenaOffer(): ArenaOfferVM | undefined {
  const run = host.ctx.arenaStore?.current();
  const heroClass = currentArenaHeroClass(run);
  const computed = buildArenaOfferFrom({
    rawChoices: host.ctx.memoryReader?.current.arenaChoices,
    rawPackages: host.ctx.memoryReader?.current.arenaPackages,
    rawPackagePopup: host.ctx.memoryReader?.current.arenaPackagePopup,
    lookupCard: (id) => host.ctx.cardsDb.get(id),
    cardsDbPresent: !!host.ctx.cardsDb,
    currentRun: run,
    maps: arenaStatMaps(),
    classOverview: {
      normal: host.ctx.cloudArenaClassOverviewNormal,
      underground: host.ctx.cloudArenaClassOverviewUg,
    },
    heroClass,
    rootOf: (id) => host.ctx.cardsDb.getRootCardId(id),
    relatedIdsOf: (id) => host.ctx.cardsDb.firestoneRelatedIds(id),
  });
  const offer = resolveArenaLiveOffer({
    computed,
    liveOffer: host.ctx.arenaStore?.liveOffer(),
    hasMemoryDraft: !!(
      host.ctx.memoryReader?.current.arenaChoices?.length ||
      host.ctx.memoryReader?.current.arenaPackagePopup?.length
    ),
    scene: host.ctx.tracker?.scene,
    draftMode: host.ctx.arenaStore?.draftMode(),
  });
  host.ctx.arenaStore?.setLiveOffer(offer);
  return offer;
}
