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
import { isBattlegroundsType } from '../shared/matches.js';
import {
  instancePresent,
  hasActiveTimer,
  timerShouldUnref,
  serviceWorkStillWanted,
  generationStillCurrent,
} from './overlayPolicy';

interface MainCloudHost {
  ctx: AppContext;
  broadcast(): void;
  bundledDataFiles(fileName: string): string[];
}

let hostRef: MainCloudHost | null = null;

/**
 * 初始化守卫：initMainCloud 之前碰到 host 会是 undefined，属性读取抛的是
 * 「Cannot read properties of undefined」——离真正的原因（boot 顺序反了）十万八千里。
 * 这里换成一句点名的错误，boot 顺序写错时第一时间就能看出是谁没初始化。
 */
function hostOf(): MainCloudHost {
  if (!hostRef) throw new Error('mainCloud: initMainCloud not called');
  return hostRef;
}
/** 连续全失败次数；成功刷新归零，stopCloudStats 也必须清掉以免禁用后再开沿用旧退避。 */
let cloudStatsRetryFailCount = 0;

export function initMainCloud(h: MainCloudHost): void {
  hostRef = h;
}

function resetCloudStatsRetryBackoff(): void {
  cloudStatsRetryFailCount = 0;
}

/** 任一地区成功解析后的刷新间隔。榜单本身按小时级变动，30 分钟只是白白多打一轮请求 */
export const BG_LEADERBOARD_REFRESH_MS = 60 * 60 * 1000;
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

/**
 * 战棋榜此刻值不值得刷（WP-D 未完成项 2）。
 *
 * 榜单只有一个用途：把对手昵称对到一个 MMR 上。非战棋对局里这份数据一行也用不上，
 * 而它每轮要向暴雪官网打十几次请求。判据取「并」：bgVM 非空是常态信号，
 * 对局元数据里的 gameType 则覆盖 bgVM 尚未成形（刚进本局、英雄选择之前）的窗口。
 */
export function bgLeaderboardWanted(bgPresent: boolean, gameType: string | undefined): boolean {
  return bgPresent || isBattlegroundsType(gameType);
}

export async function refreshBgLeaderboard(now = Date.now()): Promise<void> {
  const tracker = hostOf().ctx.tracker;
  // 模式判定放在退避判定之前：非战棋时连时间戳都不该被这条路径碰
  if (!bgLeaderboardWanted(!!tracker?.bgVM(), tracker?.gameTypeNow())) return;
  if (
    bgLeaderboardRefreshBlocked(now, hostOf().ctx.bgLeaderboardFetchedAt, bgLeaderboardFailedAt)
  ) {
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
      hostOf().ctx.bgLeaderboardFetchedAt = now;
      hostOf().ctx.bgLeaderboardRows = merged;
      bgLeaderboardFailedAt = 0;
      hostOf().broadcast();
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
  const ctx = hostOf().ctx;
  ctx.cloudRefreshGeneration++;
  if (hasActiveTimer(ctx.cloudStartupTimer)) {
    clearTimeout(ctx.cloudStartupTimer);
    ctx.cloudStartupTimer = null;
  }
  if (hasActiveTimer(ctx.cloudRefreshTimer)) {
    clearInterval(ctx.cloudRefreshTimer);
    ctx.cloudRefreshTimer = null;
  }
  if (hasActiveTimer(ctx.cloudDeckRefreshTimer)) {
    clearTimeout(ctx.cloudDeckRefreshTimer);
    ctx.cloudDeckRefreshTimer = null;
  }
  hostOf().ctx.cloudBgHeroes = null;
  hostOf().ctx.cloudArenaCards = null;
  hostOf().ctx.cloudArenaUgCards = null;
  hostOf().ctx.cloudArenaClassNormal = new Map();
  hostOf().ctx.cloudArenaClassUg = new Map();
  hostOf().ctx.cloudArenaClassOverviewNormal = null;
  hostOf().ctx.cloudArenaClassOverviewUg = null;
  hostOf().ctx.arenaClassFetchKey = null;
  hostOf().ctx.cloudArchetypes = null;
  hostOf().ctx.cloudConstructedLoaded = false;
  hostOf().ctx.cloudConstructedFormat = 'standard';
  hostOf().ctx.cloudConstructedSelection = undefined;
  hostOf().ctx.cloudConstructedDeckKey = '';
  hostOf().ctx.cloudStatsUpdatedAt = undefined;
  hostOf().ctx.cloudStatsFetchedAt = undefined;
  hostOf().ctx.cloudStatsStaleAt = undefined;
}

function scheduleCloudStatsRetry(): void {
  if (
    hasActiveTimer(hostOf().ctx.cloudStartupTimer) ||
    !hostOf().ctx.settings.all.cloudStatsEnabled
  ) {
    return;
  }
  const delay = cloudRetryBackoffMs(cloudStatsRetryFailCount);
  cloudStatsRetryFailCount += 1;
  const startupTimer = setTimeout(() => {
    hostOf().ctx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, delay);
  hostOf().ctx.cloudStartupTimer = startupTimer;
  if (timerShouldUnref(startupTimer)) startupTimer.unref();
}

function constructedMulliganSlice(): ConstructedMulliganSlice {
  if (!instancePresent(hostOf().ctx.tracker)) return {};
  return constructedMulliganSliceFrom(
    hostOf().ctx.tracker.gameVM().coinPlay,
    hostOf().ctx.tracker.oppVM().klass,
  );
}

function currentConstructedCloudFormat(): ReturnType<typeof constructedCloudFormat> {
  if (!instancePresent(hostOf().ctx.tracker)) return constructedCloudFormat();
  const game = hostOf().ctx.tracker.gameVM();
  return constructedCloudFormat(game.inGame, game.gameType, game.formatType);
}

function currentConstructedHeroClass(): string {
  if (!instancePresent(hostOf().ctx.tracker)) return '';
  const fromGame = hostOf().ctx.tracker.gameVM().myClass;
  if (fromGame) return fromGame;
  const heroDbf = hostOf().ctx.tracker.deckVM()?.heroDbf;
  if (heroDbf == null) return '';
  return hostOf().ctx.cardsDb.getByDbf(heroDbf)?.cardClass ?? '';
}

export function scheduleConstructedDeckRefresh(deck: DeckVM | null): void {
  if (!hostOf().ctx.settings.all.cloudStatsEnabled || !hostOf().ctx.cloudStats) return;
  const key = buildConstructedRefreshKey(
    constructedDeckCardIds(deck?.cards),
    constructedMulliganSlice(),
    currentConstructedCloudFormat(),
    currentConstructedHeroClass(),
  );
  if (hostOf().ctx.cloudConstructedDeckKey === key) return;
  // 卡组 / 环境变化立刻作废旧异步请求；500ms 仅合并新请求。
  // 切片段（先后手 / 对阵）变化保留旧云数据，避免换牌一开始把留牌率打成「无统计」。
  // 牌表 / 格式 / 职业变了才作废，否则刷新失败会永久展示上一套卡组的原型。
  const prevKey = hostOf().ctx.cloudConstructedDeckKey;
  if (prevKey && constructedRefreshIdentityKey(prevKey) !== constructedRefreshIdentityKey(key)) {
    hostOf().ctx.cloudConstructedLoaded = false;
    hostOf().ctx.cloudConstructedSelection = undefined;
    hostOf().ctx.cloudStatsUpdatedAt = undefined;
    hostOf().ctx.cloudStatsFetchedAt = undefined;
    hostOf().ctx.cloudStatsStaleAt = undefined;
    reloadLocalMetaStats();
  }
  hostOf().ctx.cloudRefreshGeneration++;
  hostOf().ctx.cloudConstructedDeckKey = key;
  const pending = hostOf().ctx.cloudDeckRefreshTimer;
  if (hasActiveTimer(pending)) clearTimeout(pending);
  const deckTimer = setTimeout(() => {
    hostOf().ctx.cloudDeckRefreshTimer = null;
    if (
      serviceWorkStillWanted(hostOf().ctx.isQuitting, hostOf().ctx.settings.all.cloudStatsEnabled)
    )
      void refreshCloudStats();
  }, CLOUD_DECK_REFRESH_MS);
  hostOf().ctx.cloudDeckRefreshTimer = deckTimer;
  if (timerShouldUnref(deckTimer)) deckTimer.unref();
}

/** 拉取并注入 BG / 竞技场 / 原型云统计 */
export async function refreshCloudStats(): Promise<void> {
  const service = hostOf().ctx.cloudStats;
  if (!hostOf().ctx.settings.all.cloudStatsEnabled || !service) return;
  const generation = ++hostOf().ctx.cloudRefreshGeneration;
  service.enabled = true;
  // 每次 await 之后重查：期间设置关闭或新一代刷新启动，本轮结果一律丢弃。
  const refreshStillCurrent = (): boolean =>
    hostOf().ctx.settings.all.cloudStatsEnabled &&
    generation === hostOf().ctx.cloudRefreshGeneration;
  try {
    const currentDeck = instancePresent(hostOf().ctx.tracker)
      ? hostOf().ctx.tracker.deckVM()
      : null;
    const preferredCardIds = constructedDeckCardIds(currentDeck?.cards);
    const mulliganSlice = constructedMulliganSlice();
    const constructedFormat = currentConstructedCloudFormat();
    const constructedHeroClass = currentConstructedHeroClass();
    hostOf().ctx.cloudConstructedFormat = constructedFormat;
    hostOf().ctx.cloudConstructedDeckKey = buildConstructedRefreshKey(
      preferredCardIds,
      mulliganSlice,
      constructedFormat,
      constructedHeroClass,
    );
    let constructedSelection: CloudStatsService['constructedSelection'];
    let constructedSourceUpdatedAt: number | undefined;
    let constructedFetchedAt: number | undefined;
    const svc = hostOf().ctx.cloudStats;
    if (!svc) return;
    svc.configureSlice({
      ...(await resolveArenaCloudSlice(hostOf().ctx.settings.all, async () => {
        const p = await svc.loadArenaMetaPatch();
        // D12：原型库过期判定比的是构筑补丁的版本串（36.6），不是构建号；两个字段读同一份 patches.json
        const cp = await svc.loadConstructedMetaPatch();
        if (cp?.version && cp.version !== hostOf().ctx.upstreamConstructedPatch) {
          hostOf().ctx.upstreamConstructedPatch = cp.version;
        }
        const ms = arenaPatchDateMs(p?.date, Date.now());
        if (ms != null && ms !== hostOf().ctx.arenaPatchStartMs) {
          hostOf().ctx.arenaPatchStartMs = ms;
          hostOf().ctx.arenaRevision++;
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
    const constructed = await svc.getConstructedCardStats(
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
      hostOf().broadcast();
      return;
    }
    hostOf().ctx.cloudBgHeroes = cloudMapIfNonEmpty(bg) ?? hostOf().ctx.cloudBgHeroes;
    hostOf().ctx.cloudArenaCards = cloudMapIfNonEmpty(arena) ?? hostOf().ctx.cloudArenaCards;
    hostOf().ctx.cloudArenaUgCards = cloudMapIfNonEmpty(arenaUg) ?? hostOf().ctx.cloudArenaUgCards;
    if (arenaClass?.size) hostOf().ctx.cloudArenaClassOverviewNormal = arenaClass;
    if (arenaClassUg?.size) hostOf().ctx.cloudArenaClassOverviewUg = arenaClassUg;
    if (arenaDiscover?.length) {
      hostOf().ctx.tracker?.setArenaDiscoverIds(arenaDiscover);
      // 竞技场赛季系列由这份发现池反推（L5）：轮换当天即生效，不必等仓库改 ARENA_SETS_36_0。
      // 命中太少 / 系列数离谱时 applyArenaDiscoverPool 自己回落常量并计 diag，这里只管刷新版本号。
      if (hostOf().ctx.cardsDb.applyArenaDiscoverPool(arenaDiscover)) hostOf().ctx.arenaRevision++;
    }
    hostOf().ctx.cloudArenaClassNormal = new Map();
    hostOf().ctx.cloudArenaClassUg = new Map();
    hostOf().ctx.arenaClassFetchKey = null;
    if (cloudMapSize(arena) > 0 || cloudMapSize(arenaUg) > 0) hostOf().ctx.arenaRevision++;
    void ensureArenaClassStats(currentArenaHeroClass());
    hostOf().ctx.cloudArchetypes = cloudMapIfNonEmpty(archetypes) ?? hostOf().ctx.cloudArchetypes;
    if (hasConstructed) {
      // 仅有有效新数据时重载本地再合并；部分网络失败保留上次有效 meta。
      reloadLocalMetaStats();
      hostOf().ctx.metaStats.mergeExternal(constructed);
      hostOf().ctx.metaStatsHasCloud = true;
      hostOf().ctx.metaStatsRevision++;
      hostOf().ctx.cloudConstructedLoaded = true;
      hostOf().ctx.cloudConstructedSelection = constructedSelection;
    }
    // 源自报与本地抓取时刻分开：前者可缺，后者只记**真正抓到新鲜数据**的时刻。
    hostOf().ctx.cloudStatsUpdatedAt = constructedSourceUpdatedAt;
    // D-04：updatedAt 只在新鲜路径累进。此前这里 `?? svc.staleUpdatedAt` 把「过期缓存的落盘
    // 时间」当成抓取时间填进来，状态页会拿一份几天前的缓存显示「更新于 …」——正是
    // shared/types.ts 上 cloudStatsFetchedAt 注释明令禁止的「用 stale 时间冒充抓取时间」。
    // 全部 stale 回落时 fetchedAt 保持缺省，改由 cloudStatsStaleAt 如实交代缓存时间；
    // 该路径 cloudDegraded() 同时为真，UI 已有「数据源异常」口径可依。
    hostOf().ctx.cloudStatsFetchedAt = constructedFetchedAt ?? svc.updatedAt;
    hostOf().ctx.cloudStatsStaleAt = svc.staleUpdatedAt;
    if (cloudFetchIncomplete(sizes)) {
      // 部分切片仍缺：继续累计失败次数走指数退避。此处不得归零，
      // 否则单个端点持续 404 时每轮都被重置回 60s，退避形同虚设。
      scheduleCloudStatsRetry();
    } else {
      resetCloudStatsRetryBackoff();
    }
    hostOf().broadcast();
  } catch (err) {
    if (!generationStillCurrent(generation, hostOf().ctx.cloudRefreshGeneration)) return;
    console.warn('[cloud] refresh failed', err instanceof Error ? err.message : err);
    scheduleCloudStatsRetry();
    hostOf().broadcast();
  }
}

/**
 * 设置开关驱动：按磁盘缓存年龄 TTL 感知首刷，刷完再进入固定 12h；关闭则清空。
 */
export function syncCloudStats(): void {
  stopCloudStats();
  const svc = hostOf().ctx.cloudStats;
  if (!svc) return;
  svc.configureSlice(cloudSliceFromSettings(hostOf().ctx.settings.all));
  if (!hostOf().ctx.settings.all.cloudStatsEnabled) {
    svc.enabled = false;
    // 关闭时恢复纯本地 meta
    if (instancePresent(hostOf().ctx.metaStats)) reloadLocalMetaStats();
    hostOf().broadcast();
    return;
  }
  svc.enabled = true;
  const generation = hostOf().ctx.cloudRefreshGeneration;
  // 缓存年龄异步读文件头（D-16）；期间设置又变（stopCloudStats 递增代际）则放弃本次调度
  void (async () => {
    void svc.pruneCache();
    const age = await svc.oldestCacheAgeMs();
    if (generation !== hostOf().ctx.cloudRefreshGeneration || hostOf().ctx.isQuitting) return;
    if (hasActiveTimer(hostOf().ctx.cloudStartupTimer)) return;
    // 按最老缓存年龄等到 TTL 到期再首刷；刷完才进入固定 12h，避免启动时缓存已近过期却再饿一整段 TTL。
    hostOf().ctx.cloudStartupTimer = setTimeout(() => {
      hostOf().ctx.cloudStartupTimer = null;
      void refreshCloudStats().finally(() => {
        if (!hostOf().ctx.settings.all.cloudStatsEnabled || !hostOf().ctx.cloudStats) return;
        if (hasActiveTimer(hostOf().ctx.cloudRefreshTimer)) return;
        hostOf().ctx.cloudRefreshTimer = setInterval(() => {
          void refreshCloudStats();
        }, CLOUD_CACHE_TTL_MS);
      });
    }, cloudStartupDelayMs(age));
    const startupTimer = hostOf().ctx.cloudStartupTimer;
    if (timerShouldUnref(startupTimer)) startupTimer.unref();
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
    normal: { global: hostOf().ctx.cloudArenaCards, byClass: hostOf().ctx.cloudArenaClassNormal },
    underground: {
      global: hostOf().ctx.cloudArenaUgCards,
      byClass: hostOf().ctx.cloudArenaClassUg,
    },
  };
}

/**
 * 恢复纯本地 meta（M-26）：只有合并过云数据时才需要重读 meta-stats.json；
 * 没合并过则内存里就是纯本地，跳过这次同步读盘。改动后抬 metaStatsRevision 供 buildState 记忆化失效。
 */
function reloadLocalMetaStats(): void {
  if (!hostOf().ctx.metaStatsHasCloud) return;
  hostOf().ctx.metaStats.loadFromFiles(hostOf().bundledDataFiles('meta-stats.json'), {
    demoMode: hostOf().ctx.settings.all.metaDemoMode,
  });
  hostOf().ctx.metaStatsHasCloud = false;
  hostOf().ctx.metaStatsRevision++;
}

export function currentArenaHeroClass(
  run = hostOf().ctx.arenaStore?.current(),
): string | undefined {
  return arenaHeroCardClass(run?.heroCardId, (id) => hostOf().ctx.cardsDb.get(id)?.cardClass);
}

export async function ensureArenaClassStats(heroClass?: string): Promise<void> {
  const ctx = arenaClassContext(heroClass);
  if (!ctx || !hostOf().ctx.cloudStats || !hostOf().ctx.settings.all.cloudStatsEnabled) return;
  // P2-9：两张表分属普通 / 地下两个模式，arenaCardStats 半成功（一个 200 一个 404）是常规路径。
  // 原来用 `||` 判「已有数据就别再拉」，于是任一模式先成功就永久阻塞另一模式在整个 TTL 周期内重试。
  // 改为按模式各判各的，只补拉真正缺的那一个（已有的不重复打网）。
  const needNormal = !hostOf().ctx.cloudArenaClassNormal.has(ctx);
  const needUnderground = !hostOf().ctx.cloudArenaClassUg.has(ctx);
  if (!needNormal && !needUnderground) return;
  const svc = hostOf().ctx.cloudStats;
  if (!svc) return;
  const slice = svc.currentSlice().arenaTimeSlice ?? 'last-patch';
  const key = `${ctx}@${slice}`;
  if (hostOf().ctx.arenaClassFetchKey === key) return;
  hostOf().ctx.arenaClassFetchKey = key;
  try {
    const [normal, underground] = await Promise.all([
      needNormal ? svc.arenaCardStats('arena', ctx) : null,
      needUnderground ? svc.arenaCardStats('underground', ctx) : null,
    ]);
    if (normal?.size) hostOf().ctx.cloudArenaClassNormal.set(ctx, normal);
    if (underground?.size) hostOf().ctx.cloudArenaClassUg.set(ctx, underground);
    if ((normal?.size ?? 0) > 0 || (underground?.size ?? 0) > 0) {
      hostOf().ctx.arenaRevision++;
      hostOf().broadcast();
    }
  } catch {
    /* 职业表失败保持 global，不打断选秀 */
  } finally {
    if (hostOf().ctx.arenaClassFetchKey === key) hostOf().ctx.arenaClassFetchKey = null;
  }
}

/**
 * 纯计算：不再在这里发云请求（M-12）。职业云表缺失时的拉取由 main.ts flushState 触发
 * （ensureArenaClassStats(currentArenaHeroClass())），buildState 调用栈里没有网络副作用。
 */
export function buildArenaOffer(): ArenaOfferVM | undefined {
  const run = hostOf().ctx.arenaStore?.current();
  const heroClass = currentArenaHeroClass(run);
  const computed = buildArenaOfferFrom({
    rawChoices: hostOf().ctx.memoryReader?.current.arenaChoices,
    rawPackages: hostOf().ctx.memoryReader?.current.arenaPackages,
    rawPackagePopup: hostOf().ctx.memoryReader?.current.arenaPackagePopup,
    lookupCard: (id) => hostOf().ctx.cardsDb.get(id),
    cardsDbPresent: !!hostOf().ctx.cardsDb,
    currentRun: run,
    maps: arenaStatMaps(),
    classOverview: {
      normal: hostOf().ctx.cloudArenaClassOverviewNormal,
      underground: hostOf().ctx.cloudArenaClassOverviewUg,
    },
    heroClass,
    rootOf: (id) => hostOf().ctx.cardsDb.getRootCardId(id),
    relatedIdsOf: (id) => hostOf().ctx.cardsDb.firestoneRelatedIds(id),
  });
  const offer = resolveArenaLiveOffer({
    computed,
    liveOffer: hostOf().ctx.arenaStore?.liveOffer(),
    hasMemoryDraft: !!(
      hostOf().ctx.memoryReader?.current.arenaChoices?.length ||
      hostOf().ctx.memoryReader?.current.arenaPackagePopup?.length
    ),
    scene: hostOf().ctx.tracker?.scene,
    draftMode: hostOf().ctx.arenaStore?.draftMode(),
  });
  hostOf().ctx.arenaStore?.setLiveOffer(offer);
  return offer;
}
