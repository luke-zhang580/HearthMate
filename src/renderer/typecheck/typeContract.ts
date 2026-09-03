/**
 * 渲染层类型契约检查（P1-8 的「单一来源」退化方案）。
 *
 * 背景：renderer 是浏览器 lib 的独立 tsc 工程（rootDir=src/renderer/src），
 * 直接 `import type` 主进程 types.ts 会把 main 的传递闭包（node/electron 类型面）
 * 拖进 emit 工程并违反 rootDir，结构代价过大；故保留手写 types.d.ts，
 * 用本文件做编译期一致性断言，锁死两边不再漂移。
 *
 * 口径：对每个镜像类型断言
 *  1) 双向可赋值（结构相容，抓字段类型不一致 / 必选-可选漂移）；
 *  2) 顶层键集合完全一致（抓「主进程加了可选字段渲染层没跟」——双向可赋值
 *     对缺失的可选字段是盲的）。嵌套具名类型逐个单独断言。
 *
 * 本文件只被 tsconfig.renderer.typecheck.json（noEmit）编译，
 * 由 `npm run build:test` 驱动；任一断言失败即编译报错。
 *
 * 已知无法契约锁定的渲染层类型（主进程侧无具名 VM，get-arena-runs 处内联组装）：
 * ArenaRunVM / ArenaPickVM / ArenaRunVM.refCards 行。主进程若为它们抽出具名类型，
 * 应在此补充断言。
 */

/// <reference path="../src/types.d.ts" />

import type * as M from '../../main/types';
import type {
  MatchSummary as MainMatchSummary,
  MatchSummaryBucket as MainMatchSummaryBucket,
} from '../../main/stats';
import type { SavedDeck as MainSavedDeck } from '../../main/deckLibrary';
import type {
  ArenaOfferVM as MainArenaOfferVM,
  ArenaOfferCard as MainArenaOfferCard,
} from '../../main/arenaPickScore';
import type { SimMinion as MainSimMinion } from '../../main/bgSim';
import type { CounterModes as MainCounterModes } from '../../main/hs/specialCounters';

/** 双向可赋值（深度结构相容；对「一侧缺可选字段」不敏感，需配合 SameKeys） */
type MutualAssignable<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;

/** 顶层键集合完全一致 */
type SameKeys<A, B> = [Exclude<keyof A, keyof B>] extends [never]
  ? [Exclude<keyof B, keyof A>] extends [never]
    ? true
    : false
  : false;

/** 契约 = 双向可赋值 且 顶层键一致 */
type Contract<A, B> = MutualAssignable<A, B> extends true ? SameKeys<A, B> : false;

/** 实例化即校验：Contract 不为 true 时编译失败 */
type Assert<T extends true> = T;

/* ---------- types.ts 镜像类型 ---------- */
type _CardVM = Assert<Contract<CardVM, M.CardVM>>;
type _CreatedCardVM = Assert<Contract<CreatedCardVM, M.CreatedCardVM>>;
type _SideboardGroupVM = Assert<Contract<SideboardGroupVM, M.SideboardGroupVM>>;
type _OwnHandCardVM = Assert<Contract<OwnHandCardVM, M.OwnHandCardVM>>;
type _DeckVM = Assert<Contract<DeckVM, M.DeckVM>>;
type _DeckAnalysis = Assert<Contract<DeckAnalysis, M.DeckAnalysis>>;
type _OppCardVM = Assert<Contract<OppCardVM, M.OppCardVM>>;
type _PossibleCardVM = Assert<Contract<PossibleCardVM, M.PossibleCardVM>>;
type _OppHandCardVM = Assert<Contract<OppHandCardVM, M.OppHandCardVM>>;
type _OppSummonedVM = Assert<Contract<OppSummonedVM, M.OppSummonedVM>>;
type _OppVM = Assert<Contract<OppVM, M.OppVM>>;
type _SecretCardVM = Assert<Contract<SecretCardVM, M.SecretCardVM>>;
type _SecretVM = Assert<Contract<SecretVM, M.SecretVM>>;
type _GraveCardVM = Assert<Contract<GraveCardVM, M.GraveCardVM>>;
type _GravePoolCardVM = Assert<Contract<GravePoolCardVM, M.GravePoolCardVM>>;
type _GravePoolBadgeVM = Assert<Contract<GravePoolBadgeVM, M.GravePoolBadgeVM>>;
type _GravePoolsVM = Assert<Contract<GravePoolsVM, M.GravePoolsVM>>;
type _GraveVM = Assert<Contract<GraveVM, M.GraveVM>>;
type _BoardMinionVM = Assert<Contract<BoardMinionVM, M.BoardMinionVM>>;
type _BoardVM = Assert<Contract<BoardVM, M.BoardVM>>;
type _CardLiteVM = Assert<Contract<CardLiteVM, M.CardLiteVM>>;
type _DynamicRelatedVM = Assert<Contract<DynamicRelatedVM, M.DynamicRelatedVM>>;
type _CardDetailVM = Assert<Contract<CardDetailVM, M.CardDetailVM>>;
type _CountersVM = Assert<Contract<CountersVM, M.CountersVM>>;
type _EffectVM = Assert<Contract<EffectVM, M.EffectVM>>;
type _EffectsVM = Assert<Contract<EffectsVM, M.EffectsVM>>;
type _GameChangerVM = Assert<Contract<GameChangerVM, M.GameChangerVM>>;
type _GameChangersVM = Assert<Contract<GameChangersVM, M.GameChangersVM>>;
type _MatchBgCombatMinion = Assert<Contract<MatchBgCombatMinion, M.MatchBgCombatMinion>>;
type _MatchBgCombat = Assert<Contract<MatchBgCombat, M.MatchBgCombat>>;
type _DiscoverCardVM = Assert<Contract<DiscoverCardVM, M.DiscoverCardVM>>;
type _DiscoverVM = Assert<Contract<DiscoverVM, M.DiscoverVM>>;
type _SessionRecapVM = Assert<Contract<SessionRecapVM, M.SessionRecapVM>>;
type _BgBoardCardVM = Assert<Contract<BgBoardCardVM, M.BgBoardCardVM>>;
type _BgBoardSnapVM = Assert<Contract<BgBoardSnapVM, M.BgBoardSnapVM>>;
type _BgDuoBoardVM = Assert<Contract<BgDuoBoardVM, M.BgDuoBoardVM>>;
type _BgSimResultVM = Assert<Contract<BgSimResultVM, M.BgSimResultVM>>;
type _BgHeroVM = Assert<Contract<BgHeroVM, M.BgHeroVM>>;
type _BgVM = Assert<Contract<BgVM, M.BgVM>>;
type _BgPoolVM = Assert<Contract<BgPoolVM, M.BgPoolVM>>;
type _GameVM = Assert<Contract<GameVM, M.GameVM>>;
type _AppSettings = Assert<Contract<AppSettings, M.AppSettings>>;
type _MatchPlayedCard = Assert<Contract<MatchPlayedCard, M.MatchPlayedCard>>;
type _MatchTimelinePlay = Assert<Contract<MatchTimelinePlay, M.MatchTimelinePlay>>;

/**
 * MatchRecord：get-match-page 服务端经 matchRecord.attachMatchRecordKeys 附加
 * recordKey（必有）；渲染层按防御口径声明为可选（旧调用方/直连缓存可能缺失）。
 */
type _MatchRecord = Assert<Contract<MatchRecord, M.MatchRecord & { recordKey?: string }>>;

/* ---------- AppState 及嵌套匿名结构 ---------- */
type _AppState = Assert<Contract<AppState, M.AppState>>;
type _HsVM = Assert<Contract<AppState['hs'], M.HsVM>>;
type _CardsDbVM = Assert<Contract<AppState['cardsDb'], M.CardsDbVM>>;
type _MetaStatsRow = Assert<
  Contract<NonNullable<AppState['metaStats']>[string], NonNullable<M.AppState['metaStats']>[string]>
>;
type _MetaStatsSourcesRow = Assert<
  Contract<
    NonNullable<AppState['metaStatsSources']>[string],
    NonNullable<M.AppState['metaStatsSources']>[string]
  >
>;
type _CloudVM = Assert<Contract<NonNullable<AppState['cloud']>, NonNullable<M.AppState['cloud']>>>;
type _CloudConstructed = Assert<
  Contract<
    NonNullable<NonNullable<AppState['cloud']>['constructed']>,
    NonNullable<NonNullable<M.AppState['cloud']>['constructed']>
  >
>;

/* ---------- 其他主进程模块的镜像类型 ---------- */
type _CounterModes = Assert<Contract<CounterModes, MainCounterModes>>;
type _MatchSummaryBucket = Assert<Contract<MatchSummaryBucket, MainMatchSummaryBucket>>;
type _MatchSummary = Assert<Contract<MatchSummary, MainMatchSummary>>;
type _SavedDeck = Assert<Contract<SavedDeck, MainSavedDeck>>;
type _ArenaOfferVM = Assert<Contract<ArenaOfferVM, MainArenaOfferVM>>;
type _ArenaOfferCardVM = Assert<Contract<ArenaOfferCardVM, MainArenaOfferCard>>;
/** simulate-bg-battle 载荷行与 bgSim.SimMinion 同构（主进程仍会 sanitize） */
type _SimPayloadMinion = Assert<Contract<SimPayloadMinion, MainSimMinion>>;

export {};
