/**
 * 竞技场直播三选一 + 历史每抓评分（与内存侧车 / Arena.log 解耦的纯函数）。
 * 三张候选只认侧车读到的 cardId；缺样本不下伪分。
 */
import {
  arenaActiveDraftRun,
  arenaCloudStatsOrEmpty,
  arenaHeroCardClass,
  arenaLiveDeckCardIds,
  arenaOfferCanBuild,
  arenaOfferLookupFromCard,
  flattenArenaOfferWithPackages,
  parseArenaDraftChoices,
  parseArenaDraftPackages,
  parseArenaPackagePopup,
  pickArenaStatBundle,
  scoreArenaOffer,
  scoreArenaPicksSequential,
  type ArenaOfferLookup,
  type ArenaOfferVM,
  type ArenaStatBundle,
} from './arenaPickScore';
import { arenaRunPickRows, arenaStatsModeField } from './arenaStore';
import { arenaClassWinrate, type ArenaCardCloudStat, type ArenaClassCloudStat } from './cloudStats';

export type ArenaLiveMaps = {
  normal: ArenaStatBundle<ArenaCardCloudStat>;
  underground: ArenaStatBundle<ArenaCardCloudStat>;
};

export type ArenaClassOverviewMaps = {
  normal: Map<string, ArenaClassCloudStat> | null;
  underground: Map<string, ArenaClassCloudStat> | null;
};

/**
 * Firestone ArenaOverlayDraftStatsService 曾固定地下城表（"most relevant"）。
 * 模式已知时改走真实模式表（含 classOverview / global 回退）；未知时仍默认地下城，
 * 并在 statsMode 上如实标注，让 UI 能看出数据来源模式。
 */
function arenaLiveStatMode(
  run?: { mode?: 'normal' | 'underground' } | null,
): 'normal' | 'underground' {
  return run?.mode === 'normal' || run?.mode === 'underground' ? run.mode : 'underground';
}

function pickArenaLiveScoreBundle(opts: {
  run?: { mode?: 'normal' | 'underground' } | null;
  heroClass?: string;
  maps: ArenaLiveMaps;
  classOverview?: ArenaClassOverviewMaps;
}): {
  map: ArenaStatBundle<ArenaCardCloudStat>['global'];
  statsMode?: 'normal' | 'underground';
  statsContext?: ReturnType<typeof pickArenaStatBundle>['statsContext'];
  classWr: number | undefined;
  globalStats: ArenaStatBundle<ArenaCardCloudStat>['global'] | undefined;
} {
  const runMode = arenaLiveStatMode(opts.run);
  const { map, statsMode, statsContext } = pickArenaStatBundle({
    runMode,
    heroClass: opts.heroClass,
    maps: opts.maps,
  });
  const modeMaps = runMode === 'normal' ? opts.maps.normal : opts.maps.underground;
  const classWr = arenaClassWinrate(
    runMode === 'normal' ? opts.classOverview?.normal : opts.classOverview?.underground,
    opts.heroClass,
  );
  const globalStats = statsContext && statsContext !== 'global' ? modeMaps.global : undefined;
  return { map, statsMode, statsContext, classWr, globalStats };
}

export function buildArenaOfferFrom(opts: {
  rawChoices: unknown;
  rawPackages?: unknown;
  rawPackagePopup?: unknown;
  lookupCard: (id: string) => Parameters<typeof arenaOfferLookupFromCard>[0];
  cardsDbPresent: boolean;
  currentRun?: {
    done?: boolean;
    picks?: { cardId: string }[];
    deck?: { cardId: string; count: number }[];
    mode?: 'normal' | 'underground';
    heroCardId?: string;
  } | null;
  maps: ArenaLiveMaps;
  classOverview?: ArenaClassOverviewMaps;
  heroClass?: string;
  rootOf?: (cardId: string) => string | undefined;
  relatedIdsOf?: (cardId: string) => readonly string[] | undefined;
}): ArenaOfferVM | undefined {
  const cardIds = parseArenaDraftChoices(opts.rawChoices);
  if (!arenaOfferCanBuild(cardIds, opts.cardsDbPresent ? {} : null)) {
    const popupOnly = parseArenaPackagePopup(opts.rawPackagePopup);
    if (!popupOnly || !opts.cardsDbPresent) return undefined;
    const heroClass =
      opts.heroClass ??
      arenaHeroCardClass(
        arenaActiveDraftRun(opts.currentRun)?.heroCardId,
        (id) => opts.lookupCard(id)?.cardClass,
      );
    const { map, statsMode, statsContext, classWr, globalStats } = pickArenaLiveScoreBundle({
      run: opts.currentRun,
      heroClass,
      maps: opts.maps,
      classOverview: opts.classOverview,
    });
    const cards = scoreArenaOffer({
      cardIds: popupOnly,
      pickedCardIds: arenaLiveDeckCardIds(arenaActiveDraftRun(opts.currentRun)),
      stats: arenaCloudStatsOrEmpty(map),
      globalStats,
      classWinrate: classWr,
      lookup: (id) => arenaOfferLookupFromCard(opts.lookupCard(id)),
      rootOf: opts.rootOf,
      relatedIdsOf: opts.relatedIdsOf,
    }).map((c) => ({ ...c, recommended: false, isPackageCard: true }));
    return {
      cards,
      source: 'memory',
      ...arenaStatsModeField(statsMode),
      ...(statsContext ? { statsContext } : {}),
      ...(classWr != null ? { classWr } : {}),
    };
  }
  const active = arenaActiveDraftRun(opts.currentRun);
  const heroClass =
    opts.heroClass ??
    arenaHeroCardClass(active?.heroCardId, (id) => opts.lookupCard(id)?.cardClass);
  const { map, statsMode, statsContext, classWr, globalStats } = pickArenaLiveScoreBundle({
    run: opts.currentRun,
    heroClass,
    maps: opts.maps,
    classOverview: opts.classOverview,
  });
  const lookup = (id: string) => arenaOfferLookupFromCard(opts.lookupCard(id));
  const scoreOpts = {
    pickedCardIds: arenaLiveDeckCardIds(active),
    stats: arenaCloudStatsOrEmpty(map),
    globalStats,
    classWinrate: classWr,
    lookup,
    rootOf: opts.rootOf,
    relatedIdsOf: opts.relatedIdsOf,
  };
  const parents = scoreArenaOffer({ ...scoreOpts, cardIds });
  const packages = parseArenaDraftPackages(opts.rawPackages);
  let cards = flattenArenaOfferWithPackages(
    parents,
    packages,
    (childId) =>
      scoreArenaOffer({ ...scoreOpts, cardIds: [childId] })[0] ?? {
        cardId: childId,
        name: childId,
        cost: 0,
      },
  );
  const popup = parseArenaPackagePopup(opts.rawPackagePopup);
  if (popup) {
    const have = new Set(cards.map((c) => c.cardId));
    for (const id of popup) {
      if (have.has(id)) continue;
      have.add(id);
      const [row] = scoreArenaOffer({ ...scoreOpts, cardIds: [id] });
      cards = [
        ...cards,
        {
          ...(row ?? { cardId: id, name: id, cost: 0 }),
          recommended: false,
          isPackageCard: true,
        },
      ];
    }
  }
  return {
    cards,
    source: 'memory',
    ...arenaStatsModeField(statsMode),
    ...(statsContext ? { statsContext } : {}),
    ...(classWr != null ? { classWr } : {}),
  };
}

/** 第 i 张只看见 0..i-1；无 picks 时用权威牌集快照展开（顺序即快照顺序，仍按张打分）。 */
export function scoreArenaRunPicks(opts: {
  picks: readonly { cardId: string; name: string }[];
  deck?: readonly { cardId: string; count: number }[];
  stats: Map<string, ArenaCardCloudStat> | null | undefined;
  globalStats?: Map<string, ArenaCardCloudStat> | null;
  classWinrate?: number;
  lookup: ArenaOfferLookup;
  rootOf?: (cardId: string) => string | undefined;
  relatedIdsOf?: (cardId: string) => readonly string[] | undefined;
}): ReturnType<typeof scoreArenaPicksSequential> {
  const seeds = arenaRunPickRows({
    picks: opts.picks,
    deck: opts.deck,
    rowOf: (cardId, nameHint) => ({ cardId, name: nameHint }),
  });
  return scoreArenaPicksSequential({
    picks: seeds,
    stats: arenaCloudStatsOrEmpty(opts.stats),
    globalStats: opts.globalStats,
    classWinrate: opts.classWinrate,
    lookup: opts.lookup,
    rootOf: opts.rootOf,
    relatedIdsOf: opts.relatedIdsOf,
  });
}
