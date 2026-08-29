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
  CLOUD_STATS_RETRY_MS,
  CLOUD_DECK_REFRESH_MS,
  constructedDeckCardIds,
  constructedMulliganSliceFrom,
  buildConstructedRefreshKey,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  cloudRetryShouldSchedule,
  constructedDeckKeyUnchanged,
  cloudRefreshAllowed,
  cloudRefreshStillCurrent,
  constructedStatsNonEmpty,
  cloudKeepIfNonEmpty,
  cloudMapSize,
  arenaCloudShouldBumpRevision,
  cloudServicePresent,
  cloudStatsShouldEnable,
  cloudSliceFromSettings,
  resolveArenaCloudSlice,
} from './cloudStats';
import { arenaPatchDateMs } from './arenaSeason';
import { arenaHeroCardClass, arenaClassContext, resolveArenaLiveOffer } from './arenaPickScore';
import { buildArenaOfferFrom } from './arenaLive';
import {
  BG_LEADERBOARD_REGIONS,
  bgLeaderboardUrl,
  parseBgLeaderboardRows,
  type BgLeaderboardRow,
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

export function initMainCloud(h: MainCloudHost): void {
  host = h;
}

export async function refreshBgLeaderboard(): Promise<void> {
  const now = Date.now();
  if (now - host.ctx.bgLeaderboardFetchedAt < 30 * 60 * 1000) return;
  host.ctx.bgLeaderboardFetchedAt = now;
  try {
    const pages = await Promise.allSettled(
      BG_LEADERBOARD_REGIONS.map((region) =>
        fetchJsonLimited(bgLeaderboardUrl(region, 1), {
          maxBytes: 512_000,
          timeoutMs: 8000,
          userAgent: HEARTHMATE_USER_AGENT,
        }),
      ),
    );
    const merged: BgLeaderboardRow[] = [];
    const seen = new Set<string>();
    for (const page of pages) {
      if (page.status !== 'fulfilled') continue;
      for (const row of parseBgLeaderboardRows(page.value)) {
        const key = row.name.toLowerCase();
        if (seen.has(key)) continue;
        seen.add(key);
        merged.push(row);
      }
    }
    if (merged.length) {
      host.ctx.bgLeaderboardRows = merged;
      host.broadcast();
    }
  } catch {
    /* 官方榜失败不下伪分 */
  }
}

/** 停止云统计定时器并清空内存态 */
export function stopCloudStats(): void {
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
  host.ctx.cloudConstructedSelection = undefined;
  host.ctx.cloudConstructedDeckKey = '';
  host.ctx.cloudStatsUpdatedAt = undefined;
  host.ctx.cloudStatsFetchedAt = undefined;
}

export function scheduleCloudStatsRetry(): void {
  if (
    !cloudRetryShouldSchedule(
      hasActiveTimer(host.ctx.cloudStartupTimer),
      cloudStatsShouldEnable(host.ctx.settings.all.cloudStatsEnabled),
    )
  )
    return;
  host.ctx.cloudStartupTimer = setTimeout(() => {
    host.ctx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, CLOUD_STATS_RETRY_MS);
  if (timerShouldUnref(host.ctx.cloudStartupTimer)) host.ctx.cloudStartupTimer.unref();
}

export function constructedMulliganSlice(): ConstructedMulliganSlice {
  if (!instancePresent(host.ctx.tracker)) return {};
  return constructedMulliganSliceFrom(
    host.ctx.tracker.gameVM().coinPlay,
    host.ctx.tracker.oppVM().klass,
  );
}

export function scheduleConstructedDeckRefresh(deck: DeckVM | null): void {
  if (!cloudRefreshAllowed(host.ctx.settings.all.cloudStatsEnabled, host.ctx.cloudStats)) return;
  const key = buildConstructedRefreshKey(
    constructedDeckCardIds(deck?.cards),
    constructedMulliganSlice(),
  );
  if (constructedDeckKeyUnchanged(host.ctx.cloudConstructedDeckKey, key)) return;
  // 卡组变化立刻使旧异步请求和旧建议失效；500ms 仅合并新请求，不继续展示 A 卡组切片。
  host.ctx.cloudRefreshGeneration++;
  host.ctx.cloudConstructedDeckKey = key;
  host.ctx.cloudConstructedLoaded = false;
  host.ctx.cloudConstructedSelection = undefined;
  host.ctx.cloudStatsUpdatedAt = undefined;
  host.ctx.cloudStatsFetchedAt = undefined;
  host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'));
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
  if (!cloudRefreshAllowed(host.ctx.settings.all.cloudStatsEnabled, host.ctx.cloudStats)) return;
  const generation = ++host.ctx.cloudRefreshGeneration;
  host.ctx.cloudStats.enabled = true;
  try {
    const currentDeck = instancePresent(host.ctx.tracker) ? host.ctx.tracker.deckVM() : null;
    const preferredCardIds = constructedDeckCardIds(currentDeck?.cards);
    const mulliganSlice = constructedMulliganSlice();
    host.ctx.cloudConstructedDeckKey = buildConstructedRefreshKey(preferredCardIds, mulliganSlice);
    let constructedSelection: CloudStatsService['constructedSelection'];
    let constructedSourceUpdatedAt: number | undefined;
    let constructedFetchedAt: number | undefined;
    const svc = host.ctx.cloudStats;
    svc.configureSlice(
      await resolveArenaCloudSlice(host.ctx.settings.all, async () => {
        const p = await svc.loadArenaMetaPatch();
        const ms = arenaPatchDateMs(p?.date, Date.now());
        if (ms != null && ms !== host.ctx.arenaPatchStartMs) {
          host.ctx.arenaPatchStartMs = ms;
          host.ctx.arenaRevision++;
        }
        return p;
      }),
    );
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
    if (
      !cloudRefreshStillCurrent(
        host.ctx.settings.all.cloudStatsEnabled,
        generation,
        host.ctx.cloudRefreshGeneration,
      )
    )
      return;
    // overview 已由 constructedArchetypes 写入缓存；复用它，避免冷缓存并发请求两次同一端点。
    const constructed = await host.ctx.cloudStats.getConstructedCardStats(
      preferredCardIds,
      (selection, timestamps) => {
        constructedSelection = selection;
        constructedSourceUpdatedAt = timestamps?.sourceUpdatedAt;
        constructedFetchedAt = timestamps?.fetchedAt;
      },
      mulliganSlice,
    );
    if (
      !cloudRefreshStillCurrent(
        host.ctx.settings.all.cloudStatsEnabled,
        generation,
        host.ctx.cloudRefreshGeneration,
      )
    )
      return;
    const hasConstructed = constructedStatsNonEmpty(constructed);
    const sizes = {
      bg: cloudMapSize(bg),
      arena: cloudMapSize(arena),
      arenaUg: cloudMapSize(arenaUg),
      archetypes: cloudMapSize(archetypes),
      constructed: hasConstructed,
    };
    if (!cloudFetchHasAny(sizes)) {
      // 全失败不得伪报“刚更新”；短退避重试，而不是等待下一个 12h 周期。
      scheduleCloudStatsRetry();
      host.broadcast();
      return;
    }
    host.ctx.cloudBgHeroes = cloudKeepIfNonEmpty(bg, host.ctx.cloudBgHeroes);
    host.ctx.cloudArenaCards = cloudKeepIfNonEmpty(arena, host.ctx.cloudArenaCards);
    host.ctx.cloudArenaUgCards = cloudKeepIfNonEmpty(arenaUg, host.ctx.cloudArenaUgCards);
    if (arenaClass?.size) host.ctx.cloudArenaClassOverviewNormal = arenaClass;
    if (arenaClassUg?.size) host.ctx.cloudArenaClassOverviewUg = arenaClassUg;
    if (arenaDiscover?.length) host.ctx.tracker?.setArenaDiscoverIds(arenaDiscover);
    host.ctx.cloudArenaClassNormal = new Map();
    host.ctx.cloudArenaClassUg = new Map();
    host.ctx.arenaClassFetchKey = null;
    if (arenaCloudShouldBumpRevision(cloudMapSize(arena), cloudMapSize(arenaUg)))
      host.ctx.arenaRevision++;
    void ensureArenaClassStats(currentArenaHeroClass());
    host.ctx.cloudArchetypes = cloudKeepIfNonEmpty(archetypes, host.ctx.cloudArchetypes);
    if (constructedStatsNonEmpty(constructed)) {
      // 仅有有效新数据时重载本地再合并；部分网络失败保留上次有效 meta。
      host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'));
      host.ctx.metaStats.mergeExternal(constructed);
      host.ctx.cloudConstructedLoaded = true;
      host.ctx.cloudConstructedSelection = constructedSelection;
    }
    // 源自报与本地抓取时刻分开：前者可缺；后者在任一切片成功时必须有，否则状态页会永远「拉取中」。
    host.ctx.cloudStatsUpdatedAt = constructedSourceUpdatedAt;
    host.ctx.cloudStatsFetchedAt = constructedFetchedAt ?? svc.updatedAt;
    if (cloudFetchIncomplete(sizes)) {
      scheduleCloudStatsRetry();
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
 * 设置开关驱动：开启后立即预热（smoke 无延迟），并每 12h 刷新；关闭则清空。
 */
export function syncCloudStats(): void {
  stopCloudStats();
  if (!cloudServicePresent(host.ctx.cloudStats)) return;
  host.ctx.cloudStats.configureSlice(cloudSliceFromSettings(host.ctx.settings.all));
  if (!cloudStatsShouldEnable(host.ctx.settings.all.cloudStatsEnabled)) {
    host.ctx.cloudStats.enabled = false;
    // 关闭时恢复纯本地 meta
    if (instancePresent(host.ctx.metaStats)) {
      host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'));
    }
    host.broadcast();
    return;
  }
  host.ctx.cloudStats.enabled = true;
  const delay = 0; // 启动后立即预热
  host.ctx.cloudStartupTimer = setTimeout(() => {
    host.ctx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, delay);
  host.ctx.cloudRefreshTimer = setInterval(() => {
    void refreshCloudStats();
  }, CLOUD_CACHE_TTL_MS);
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

export function currentArenaHeroClass(run = host.ctx.arenaStore?.current()): string | undefined {
  return arenaHeroCardClass(run?.heroCardId, (id) => host.ctx.cardsDb.get(id)?.cardClass);
}

export async function ensureArenaClassStats(heroClass?: string): Promise<void> {
  const ctx = arenaClassContext(heroClass);
  if (!ctx || !host.ctx.cloudStats || !host.ctx.settings.all.cloudStatsEnabled) return;
  if (host.ctx.cloudArenaClassNormal.has(ctx) || host.ctx.cloudArenaClassUg.has(ctx)) return;
  const slice = host.ctx.cloudStats.currentSlice().arenaTimeSlice ?? 'last-patch';
  const key = `${ctx}@${slice}`;
  if (host.ctx.arenaClassFetchKey === key) return;
  host.ctx.arenaClassFetchKey = key;
  try {
    const [normal, underground] = await Promise.all([
      host.ctx.cloudStats.arenaCardStats('arena', ctx),
      host.ctx.cloudStats.arenaCardStats('underground', ctx),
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

export function buildArenaOffer(): ArenaOfferVM | undefined {
  const run = host.ctx.arenaStore?.current();
  const heroClass = currentArenaHeroClass(run);
  void ensureArenaClassStats(heroClass);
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
  });
  host.ctx.arenaStore?.setLiveOffer(offer);
  return offer;
}
