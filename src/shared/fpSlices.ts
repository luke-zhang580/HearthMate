/**
 * 主窗各标签页的内容指纹切片（纯函数；渲染层 appDeck / appArena 用，测试可直接 import）。
 * 原则：render 读到的每个字段都必须进切片，否则该字段变化时 DOM 不重建（§3.5 指纹漏项）。
 * 表驱动测试在 src/test/rendererShared.test.ts：改字段 → 切片必变。
 */
import type { AppState, ArenaOfferVM, DeckVM } from './contract/index.js';

export interface DeckPanelStructureInput {
  lang: string;
  deck: DeckVM | null | undefined;
  game: { inGame: boolean; result?: string | null; gameType?: string | null };
  /** 分析缓存状态：null（无卡组码）/ 'pending' / 'failed' / 分析结果对象 */
  analysis: unknown;
  /** 战绩缓存版本：对阵分布（renderDeckMatchup）读 matchesCache / matchesSummary（R-15） */
  matchesRev: number;
  /** 当前生效的摘要键（摘要与筛选键不一致时对阵分布回退本地口径） */
  summaryKey: string;
  /**
   * 卡组统计缓存版本（appDeckLib.getDeckStatsRev）：对阵分布读 ensureDeckStats，首次未命中
   * 只发请求不出图；统计回包后版本自增 → 指纹必变 → 整页重建补出图（X-03）
   */
  deckStatsRev: number;
}

/** 卡组页结构指纹：行集合/顺序与静态展示位、来源/分析状态、战绩版本——变化整页重建 */
export function deckPanelStructureSlice(input: DeckPanelStructureInput): unknown {
  const deck = input.deck;
  return {
    lang: input.lang,
    deck: deck
      ? {
          name: deck.name,
          source: deck.source,
          code: deck.code ?? null,
          unknownCount: deck.unknownCount,
          runes: deck.runes ?? null,
          sideboards: deck.sideboards,
          createdCards: deck.createdCards,
          mulliganHand: deck.mulliganHand ?? null,
          cards: deck.cards.map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
          record: deck.record ?? null,
        }
      : null,
    game: {
      inGame: input.game.inGame,
      result: input.game.result ?? null,
      gameType: input.game.gameType ?? null,
    },
    analysis: input.analysis,
    matchesRev: input.matchesRev,
    summaryKey: input.summaryKey,
    deckStatsRev: input.deckStatsRev,
  };
}

/** 卡组页数值指纹：每行 remaining、totalRemaining、handSize——变化只做原位 patch */
export function deckPanelValueSlice(deck: DeckVM | null | undefined): unknown {
  return deck
    ? { r: deck.cards.map((c) => c.remaining), total: deck.totalRemaining, hand: deck.handSize }
    : null;
}

export interface ArenaPanelInput {
  lang: string;
  rev: number;
  showAll: boolean;
  refCollapsed: boolean;
  offer: ArenaOfferVM | undefined | null;
  memoryReaderEnabled: boolean | undefined;
  cloudStatsEnabled: boolean | undefined;
  classLadder: NonNullable<AppState['cloud']>['arenaClasses'] | undefined | null;
  /** 赛季摘要整体进指纹：渲染读 games/wins/losses/avgWins/avgScore/highWins，不止 startTs（R-20） */
  season: AppState['hs']['arenaSeason'] | undefined | null;
  /** 拉取失败态（R-06）：失败提示要能显示/消失 */
  loadError: boolean;
  /** 地下竞技场重抽参考（WP-4D，F1-06 b）：整副排序与「可考虑替换」标记整份进指纹 */
  redraft?: AppState['hs']['arenaRedraft'] | null;
}

export function arenaPanelSlice(input: ArenaPanelInput): unknown {
  return {
    lang: input.lang,
    rev: input.rev,
    showAll: input.showAll,
    refCollapsed: input.refCollapsed,
    offer: input.offer ?? null,
    mem: !!input.memoryReaderEnabled,
    cloud: !!input.cloudStatsEnabled,
    classLadder: input.classLadder ?? null,
    season: input.season ?? null,
    loadError: input.loadError,
    redraft: input.redraft ?? null,
  };
}
