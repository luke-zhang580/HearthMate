/**
 * 渲染层全局类型：与主进程共享的 VM 形状直接来自 src/shared/types.ts（import() 类型别名，
 * 不再手工镜像）；本文件只保留渲染层独有的声明（ArenaPickVM/ArenaRunVM、preload 桥 API、Window）。
 */
type CardVM = import('../../shared/types.js').CardVM;

type CreatedCardVM = import('../../shared/types.js').CreatedCardVM;

type SideboardGroupVM = import('../../shared/types.js').SideboardGroupVM;

type OwnHandCardVM = import('../../shared/types.js').OwnHandCardVM;

type DeckVM = import('../../shared/types.js').DeckVM;

type OppCardVM = import('../../shared/types.js').OppCardVM;

type PossibleCardVM = import('../../shared/types.js').PossibleCardVM;

type OppHandCardVM = import('../../shared/types.js').OppHandCardVM;

type OppSummonedVM = import('../../shared/types.js').OppSummonedVM;

type OppVM = import('../../shared/types.js').OppVM;

type GameVM = import('../../shared/types.js').GameVM;

type DiscoverCardVM = import('../../shared/types.js').DiscoverCardVM;

type DiscoverVM = import('../../shared/types.js').DiscoverVM;

type SessionRecapVM = import('../../shared/types.js').SessionRecapVM;

/* ---- 计数器显隐模式（与 hs/specialCounters 同口径；typecheck 契约锁定） ---- */
type CounterVis = 'auto' | 'always' | 'never';
type SpecialCounterId = import('../../shared/counters.js').SpecialCounterId;
type CounterSideModes = import('../../shared/counters.js').CounterSideModes;
type CounterModes = import('../../shared/counters.js').CounterModes;

type AppSettings = import('../../shared/types.js').AppSettings;

type SecretCardVM = import('../../shared/types.js').SecretCardVM;

type SecretVM = import('../../shared/types.js').SecretVM;

type GraveCardVM = import('../../shared/types.js').GraveCardVM;

type GravePoolCardVM = import('../../shared/types.js').GravePoolCardVM;

type GravePoolBadgeVM = import('../../shared/types.js').GravePoolBadgeVM;

type GravePoolsVM = import('../../shared/types.js').GravePoolsVM;

type GraveVM = import('../../shared/types.js').GraveVM;

type BoardMinionVM = import('../../shared/types.js').BoardMinionVM;

type BoardVM = import('../../shared/types.js').BoardVM;

type CountersVM = import('../../shared/types.js').CountersVM;

type EffectVM = import('../../shared/types.js').EffectVM;

type EffectsVM = import('../../shared/types.js').EffectsVM;

type GameChangerReason = GameChangerVM['reason'];

type GameChangerVM = import('../../shared/types.js').GameChangerVM;

type GameChangersVM = import('../../shared/types.js').GameChangersVM;

type BgBoardCardVM = import('../../shared/types.js').BgBoardCardVM;

type SimPayloadMinion = import('../../shared/types.js').SimMinion;

type BgBoardSnapVM = import('../../shared/types.js').BgBoardSnapVM;

type BgDuoBoardVM = import('../../shared/types.js').BgDuoBoardVM;

type BgSimResultVM = import('../../shared/types.js').BgSimResultVM;

type BgHeroVM = import('../../shared/types.js').BgHeroVM;

type BgVM = import('../../shared/types.js').BgVM;

type BgPoolVM = import('../../shared/types.js').BgPoolVM;

type CardLiteVM = import('../../shared/types.js').CardLiteVM;

type DynamicRelatedVM = import('../../shared/types.js').DynamicRelatedVM;

type CardDetailVM = import('../../shared/types.js').CardDetailVM;

type MatchPlayedCard = import('../../shared/types.js').MatchPlayedCard;

type MatchTimelinePlay = import('../../shared/types.js').MatchTimelinePlay;

type MatchBgCombatMinion = import('../../shared/types.js').MatchBgCombatMinion;

type MatchBgCombat = import('../../shared/types.js').MatchBgCombat;

/** get-match-page 经 attachMatchRecordKeys 附加 recordKey（必有）；渲染层按防御口径声明为可选。 */
type MatchRecord = import('../../shared/types.js').MatchRecord & { recordKey?: string };

type MatchSummaryBucket = import('../../shared/types.js').MatchSummaryBucket;

type MatchSummary = import('../../shared/types.js').MatchSummary;

type SavedDeck = import('../../shared/types.js').SavedDeck;

type DeckAnalysis = import('../../shared/types.js').DeckAnalysis;

type ArenaOfferCardVM = import('../../shared/types.js').ArenaOfferCard;

type ArenaOfferVM = import('../../shared/types.js').ArenaOfferVM;

interface ArenaPickVM {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrN?: number;
  n?: number;
  wrKind?: 'deck' | 'drawn';
  wrLowerBound?: number;
  deckAdj?: number;
  rankScore?: number;
  pickRate?: number;
  synergies?: string[];
}

interface ArenaRunVM {
  id: string;
  startTs: number;
  heroCardId?: string;
  heroName?: string;
  picks: ArenaPickVM[];
  done?: boolean;
  mode?: 'normal' | 'underground';
  /** 实际使用的云统计模式；缺失表示没有跨模式回退。 */
  statsMode?: 'normal' | 'underground';
  wins: number;
  losses: number;
  /** 本地三选一投影套分均值；无评分缺省 */
  score?: number;
  /** 地下竞技场重抽（redraft）进行中 */
  redrafting?: boolean;
  /** 权威卡组快照；旧存档可缺省。 */
  deck?: { cardId: string; count: number }[];
  /** 当前三选一评分（仅进行中且内存读到候选） */
  offer?: ArenaOfferVM;
  /** 进行中 run 的云端高胜率参考（职业+中立，按 wr 降序最多 30） */
  refCards?: {
    cardId: string;
    name: string;
    cost: number;
    klass: string;
    wr: number;
    /** 当前 wr 指标的样本量 */
    n: number;
    /** 当前模式中被提供的次数（牌池合法性依据） */
    offeredN: number;
    pickRate?: number;
    /** wr 取值来源：deckWr 优先于 drawnWr */
    wrKind?: 'deck' | 'drawn';
  }[];
}

type AppState = import('../../shared/types.js').AppState;

/**
 * 主窗口 preload（preload.ts）的真实暴露面。
 * toggleSecret / simulateBgBattle 仅悬浮层暴露，主窗不可调（见 OverlayApi）。
 */
interface MainApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /** 订阅状态推送；返回 unsubscribe（与 preload 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  setLang(lang: string): Promise<{ ok: boolean; error: string | null }>;
  setSetting(patch: Partial<AppSettings>): Promise<{ ok: boolean; error: string | null }>;
  importDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearDeck(): Promise<void>;
  importOppDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearOppDeck(): Promise<void>;
  refreshCards(): Promise<void>;
  getMatchPage(query: {
    offset?: number;
    limit?: number;
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }): Promise<{ records: MatchRecord[]; total: number }>;
  getMatchSummary(query: {
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }): Promise<MatchSummary>;
  getArenaRuns(): Promise<ArenaRunVM[]>;
  setArenaMode(runId: string, mode: 'normal' | 'underground'): Promise<boolean>;
  setMatchNote(key: string, note: string): Promise<boolean>;
  exportMatchesCsv(): Promise<{ ok: boolean; path?: string; error?: string }>;
  backupData(): Promise<{ ok: boolean; copied: string[]; path?: string; error?: string }>;
  /** 手动清除全部战绩：主进程二次确认、先备份为 matches.pre-clear-<ts>.json 再清空（M-01） */
  clearMatches(): Promise<{ ok: boolean; cleared: number; backupPath?: string; error?: string }>;
  /** 保存并复制战绩分享图（dataURL → PNG） */
  encodeDeck(payload: {
    format: number;
    heroes: number[];
    cards: [number, number][];
    sideboards?: { card: number; owner: number; count: number }[];
  }): Promise<{ ok: boolean; code?: string; error?: string | null }>;
  importOppFromMatch(key: string): Promise<{ ok: boolean; error?: string | null }>;
  exportMatchReplay(key: string): Promise<{ ok: boolean; path?: string; error?: string }>;
  searchCards(
    query:
      | string
      | { query?: string; cardClass?: string; rarity?: string; type?: string; cost?: string },
  ): Promise<
    {
      cardId: string;
      name: string;
      cost: number;
      dbfId?: number;
      rarity?: string;
      cardClass?: string;
      type?: string;
    }[]
  >;
  saveShareImage(dataURL: string): Promise<{ ok: boolean; path?: string; error?: string }>;
  deckLibList(): Promise<SavedDeck[]>;
  /** 分析卡组码：曲线/类型/尘/符文；解析失败返回 null */
  analyzeDeck(code: string): Promise<DeckAnalysis | null>;
  deckLibSave(payload: {
    name: string;
    code: string;
    tags?: string[];
    notes?: string;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibUpdate(payload: {
    id: string;
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibDelete(id: string): Promise<{ ok: boolean; error: string | null }>;
  deckLibSaveCurrent(): Promise<{ ok: boolean; error: string | null }>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  openLogsDir(): Promise<{ ok: boolean; error?: string }>;
  /** OBS 浏览器源地址；服务未就绪/启动失败时为 null（仅主窗 preload 暴露） */
  getHttpOverlayUrl(): Promise<string | null>;
  rotateHttpOverlayToken(): Promise<{ ok: boolean; url?: string | null; error?: string | null }>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  /** 剪贴板检测到卡组码时回调；返回 unsubscribe（与 preload 实现一致） */
  onClipboardDeck(cb: (code: string) => void): () => void;
}

/**
 * 悬浮层 / 独立面板窗口 preload（preload-overlay.ts）的最小暴露面。
 * 文件对话框、CSV 导出、卡组库 CRUD、剪贴板订阅等特权 API 不在此面上，
 * 类型层面即不可调用（消除旧「并集声明」的误导）。
 */
interface OverlayApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /** 订阅状态推送；返回 unsubscribe（与 preload 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  /**
   * 仅 overlayPos* / overlaySize* 键会透传（preload 层过滤）；
   * patch 全部被过滤时不发 IPC，返回 undefined。
   */
  setSetting(
    patch: Partial<AppSettings>,
  ): Promise<{ ok: boolean; error: string | null } | undefined>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  toggleSecret(cardId: string): Promise<void>;
  /** 战棋本地战斗模拟（重摆时重跑；仅悬浮层 preload 暴露） */
  simulateBgBattle(payload: {
    mine: SimPayloadMinion[];
    opp: SimPayloadMinion[];
    myTier?: number;
    oppTier?: number;
    iterations?: number;
    myHero?: string;
    oppHero?: string;
    myHealth?: number;
    oppHealth?: number;
    currentTurn?: number;
    numberOfPlayersAlive?: number;
    searchBest?: boolean;
    /** 白名单内异常 cardId；非白名单局 UI 已挡重摆 */
    anomalies?: string[];
    /** 本局可用部落（BACON_SUBSET 字符串）；sanitize 映射为 Race 整型 */
    availableRaces?: string[];
    /** 已映射的 Race 整型；与 availableRaces 二选一，空/未知不传 */
    validTribes?: number[];
  }): Promise<BgSimResultVM>;
}

interface Window {
  /**
   * 运行时每个窗口只有其中一个面（由加载的 preload 决定）：
   * app.ts 在模块顶部收窄为 MainApi，overlay.ts 收窄为 OverlayApi。
   */
  api: MainApi | OverlayApi;
}
type CounterVis = import('../../shared/counters.js').CounterVis;
type SpecialCounterId =
  | 'fatigue'
  | 'died'
  | 'drawn'
  | 'played'
  | 'atk'
  | 'schools'
  | 'corpses'
  | 'corpsesSpent'
  | 'excavate'
  | 'dragons'
  | 'maxResources'
  | 'overload'
  | 'spells'
  | 'elementals'
  | 'heroPower'
  | 'menagerie'
  | 'classPlayed'
  | 'cthun'
  | 'jade'
  | 'galakrond'
  | 'cthunShattered'
  | 'pogo'
  | 'watchPost'
  | 'libram'
  | 'relic'
  | 'abyssalCurse'
  | 'imbue'
  | 'starship'
  | 'secrets'
  | 'holy'
  | 'starshipPieces'
  | 'spellsPlayed'
  | 'combo'
  | 'otherClass'
  | 'shuffled'
  | 'discovers'
  | 'heroAttacks'
  | 'elementalStreak'
  | 'locationsUsed'
  | 'damageOnTurn'
  | 'dragonsSummoned'
  | 'piratesSummoned'
  | 'treants'
  | 'treantsDead'
  | 'earthenGolem'
  | 'volatileSkeleton'
  | 'elwynnBoar'
  | 'chaoticTendril'
  | 'ceaseless'
  | 'dragonsInHand'
  | 'notInDeck'
  | 'overloadGame'
  | 'spellMana'
  | 'libramReduction';
type CounterSideModes = { mine: CounterVis; opp: CounterVis };
type CounterModes = Record<SpecialCounterId, CounterSideModes>;

type AppSettings = import('../../shared/types.js').AppSettings;

type SecretCardVM = import('../../shared/types.js').SecretCardVM;

type SecretVM = import('../../shared/types.js').SecretVM;

type GraveCardVM = import('../../shared/types.js').GraveCardVM;

type GravePoolCardVM = import('../../shared/types.js').GravePoolCardVM;

type GravePoolBadgeVM = import('../../shared/types.js').GravePoolBadgeVM;

type GravePoolsVM = import('../../shared/types.js').GravePoolsVM;

type GraveVM = import('../../shared/types.js').GraveVM;

type BoardMinionVM = import('../../shared/types.js').BoardMinionVM;

type BoardVM = import('../../shared/types.js').BoardVM;

type CountersVM = import('../../shared/types.js').CountersVM;

type EffectVM = import('../../shared/types.js').EffectVM;

type EffectsVM = import('../../shared/types.js').EffectsVM;

type GameChangerReason = 'quest' | 'location' | 'legendary' | 'titan' | 'objective';

type GameChangerVM = import('../../shared/types.js').GameChangerVM;

type GameChangersVM = import('../../shared/types.js').GameChangersVM;

type BgBoardCardVM = import('../../shared/types.js').BgBoardCardVM;

type SimPayloadMinion = import('../../shared/types.js').SimMinion;

type BgBoardSnapVM = import('../../shared/types.js').BgBoardSnapVM;

type BgDuoBoardVM = import('../../shared/types.js').BgDuoBoardVM;

type BgSimResultVM = import('../../shared/types.js').BgSimResultVM;

type BgHeroVM = import('../../shared/types.js').BgHeroVM;

type BgVM = import('../../shared/types.js').BgVM;

type BgPoolVM = import('../../shared/types.js').BgPoolVM;

type CardLiteVM = import('../../shared/types.js').CardLiteVM;

type DynamicRelatedVM = import('../../shared/types.js').DynamicRelatedVM;

type CardDetailVM = import('../../shared/types.js').CardDetailVM;

type MatchPlayedCard = import('../../shared/types.js').MatchPlayedCard;

type MatchTimelinePlay = import('../../shared/types.js').MatchTimelinePlay;

type MatchBgCombatMinion = import('../../shared/types.js').MatchBgCombatMinion;

type MatchBgCombat = import('../../shared/types.js').MatchBgCombat;

interface MatchRecord {
  ts: number;
  /** 主进程生成的稳定 UI/笔记定位键；旧调用方可能缺失 */
  recordKey?: string;
  sourceKey?: string;
  gameType?: string;
  formatType?: string;
  scenarioId?: number;
  myClass?: string;
  oppClass?: string;
  myName?: string;
  oppName?: string;
  result: string;
  turns: number;
  deckName?: string;
  deckCode?: string;
  durationSec: number;
  /** 我方本局打出的牌；旧记录可能缺失 */
  myPlayed?: MatchPlayedCard[];
  /** 对手本局打出的牌；旧记录可能缺失 */
  oppPlayed?: MatchPlayedCard[];
  /** 构筑对局逐次打出；缺省表示旧记录未采集 */
  timeline?: MatchTimelinePlay[];
  /** 用户笔记（文字版战斗回顾） */
  note?: string;
  /** 战棋：我方最终名次（1–8）；非战棋或缺省时不填 */
  bgPlace?: number;
  /** 战棋：我方英雄 cardId */
  bgHeroCardId?: string;
  /** 战棋：我方英雄名（cardsDb 解析） */
  bgHeroName?: string;
  bgRating?: number;
  bgLastCombat?: MatchBgCombat;
  rank?: { league?: number; stars?: number; legend?: number };
  coinPlay?: 'coin' | 'play';
}

type MatchSummaryBucket = import('../../shared/types.js').MatchSummaryBucket;

type MatchSummary = import('../../shared/types.js').MatchSummary;

type SavedDeck = import('../../shared/types.js').SavedDeck;

type DeckAnalysis = import('../../shared/types.js').DeckAnalysis;

type ArenaOfferCardVM = import('../../shared/types.js').ArenaOfferCard;

type ArenaOfferVM = import('../../shared/types.js').ArenaOfferVM;

interface ArenaPickVM {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrN?: number;
  n?: number;
  wrKind?: 'deck' | 'drawn';
  wrLowerBound?: number;
  deckAdj?: number;
  rankScore?: number;
  pickRate?: number;
  synergies?: string[];
}

interface ArenaRunVM {
  id: string;
  startTs: number;
  heroCardId?: string;
  heroName?: string;
  picks: ArenaPickVM[];
  done?: boolean;
  mode?: 'normal' | 'underground';
  /** 实际使用的云统计模式；缺失表示没有跨模式回退。 */
  statsMode?: 'normal' | 'underground';
  wins: number;
  losses: number;
  /** 本地三选一投影套分均值；无评分缺省 */
  score?: number;
  /** 地下竞技场重抽（redraft）进行中 */
  redrafting?: boolean;
  /** 权威卡组快照；旧存档可缺省。 */
  deck?: { cardId: string; count: number }[];
  /** 当前三选一评分（仅进行中且内存读到候选） */
  offer?: ArenaOfferVM;
  /** 进行中 run 的云端高胜率参考（职业+中立，按 wr 降序最多 30） */
  refCards?: {
    cardId: string;
    name: string;
    cost: number;
    klass: string;
    wr: number;
    /** 当前 wr 指标的样本量 */
    n: number;
    /** 当前模式中被提供的次数（牌池合法性依据） */
    offeredN: number;
    pickRate?: number;
    /** wr 取值来源：deckWr 优先于 drawnWr */
    wrKind?: 'deck' | 'drawn';
  }[];
}

type AppState = import('../../shared/types.js').AppState;

/**
 * 主窗口 preload（preload.ts）的真实暴露面。
 * toggleSecret / simulateBgBattle 仅悬浮层暴露，主窗不可调（见 OverlayApi）。
 */
interface MainApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /** 订阅状态推送；返回 unsubscribe（与 preload 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  setLang(lang: string): Promise<{ ok: boolean; error: string | null }>;
  setSetting(patch: Partial<AppSettings>): Promise<{ ok: boolean; error: string | null }>;
  importDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearDeck(): Promise<void>;
  importOppDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearOppDeck(): Promise<void>;
  refreshCards(): Promise<void>;
  getMatchPage(query: {
    offset?: number;
    limit?: number;
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }): Promise<{ records: MatchRecord[]; total: number }>;
  getMatchSummary(query: {
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }): Promise<MatchSummary>;
  getArenaRuns(): Promise<ArenaRunVM[]>;
  setArenaMode(runId: string, mode: 'normal' | 'underground'): Promise<boolean>;
  setMatchNote(key: string, note: string): Promise<boolean>;
  exportMatchesCsv(): Promise<{ ok: boolean; path?: string; error?: string }>;
  backupData(): Promise<{ ok: boolean; copied: string[]; path?: string; error?: string }>;
  /** 手动清除全部战绩：主进程二次确认、先备份为 matches.pre-clear-<ts>.json 再清空（M-01） */
  clearMatches(): Promise<{ ok: boolean; cleared: number; backupPath?: string; error?: string }>;
  /** 保存并复制战绩分享图（dataURL → PNG） */
  encodeDeck(payload: {
    format: number;
    heroes: number[];
    cards: [number, number][];
    sideboards?: { card: number; owner: number; count: number }[];
  }): Promise<{ ok: boolean; code?: string; error?: string | null }>;
  importOppFromMatch(key: string): Promise<{ ok: boolean; error?: string | null }>;
  exportMatchReplay(key: string): Promise<{ ok: boolean; path?: string; error?: string }>;
  searchCards(
    query:
      | string
      | { query?: string; cardClass?: string; rarity?: string; type?: string; cost?: string },
  ): Promise<
    {
      cardId: string;
      name: string;
      cost: number;
      dbfId?: number;
      rarity?: string;
      cardClass?: string;
      type?: string;
    }[]
  >;
  saveShareImage(dataURL: string): Promise<{ ok: boolean; path?: string; error?: string }>;
  deckLibList(): Promise<SavedDeck[]>;
  /** 分析卡组码：曲线/类型/尘/符文；解析失败返回 null */
  analyzeDeck(code: string): Promise<DeckAnalysis | null>;
  deckLibSave(payload: {
    name: string;
    code: string;
    tags?: string[];
    notes?: string;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibUpdate(payload: {
    id: string;
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibDelete(id: string): Promise<{ ok: boolean; error: string | null }>;
  deckLibSaveCurrent(): Promise<{ ok: boolean; error: string | null }>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  openLogsDir(): Promise<{ ok: boolean; error?: string }>;
  /** OBS 浏览器源地址；服务未就绪/启动失败时为 null（仅主窗 preload 暴露） */
  getHttpOverlayUrl(): Promise<string | null>;
  rotateHttpOverlayToken(): Promise<{ ok: boolean; url?: string | null; error?: string | null }>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  /** 剪贴板检测到卡组码时回调；返回 unsubscribe（与 preload 实现一致） */
  onClipboardDeck(cb: (code: string) => void): () => void;
}

/**
 * 悬浮层 / 独立面板窗口 preload（preload-overlay.ts）的最小暴露面。
 * 文件对话框、CSV 导出、卡组库 CRUD、剪贴板订阅等特权 API 不在此面上，
 * 类型层面即不可调用（消除旧「并集声明」的误导）。
 */
interface OverlayApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /** 订阅状态推送；返回 unsubscribe（与 preload 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  /**
   * 仅 overlayPos* / overlaySize* 键会透传（preload 层过滤）；
   * patch 全部被过滤时不发 IPC，返回 undefined。
   */
  setSetting(
    patch: Partial<AppSettings>,
  ): Promise<{ ok: boolean; error: string | null } | undefined>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  toggleSecret(cardId: string): Promise<void>;
  /** 战棋本地战斗模拟（重摆时重跑；仅悬浮层 preload 暴露） */
  simulateBgBattle(payload: {
    mine: SimPayloadMinion[];
    opp: SimPayloadMinion[];
    myTier?: number;
    oppTier?: number;
    iterations?: number;
    myHero?: string;
    oppHero?: string;
    myHealth?: number;
    oppHealth?: number;
    currentTurn?: number;
    numberOfPlayersAlive?: number;
    searchBest?: boolean;
    /** 白名单内异常 cardId；非白名单局 UI 已挡重摆 */
    anomalies?: string[];
    /** 本局可用部落（BACON_SUBSET 字符串）；sanitize 映射为 Race 整型 */
    availableRaces?: string[];
    /** 已映射的 Race 整型；与 availableRaces 二选一，空/未知不传 */
    validTribes?: number[];
  }): Promise<BgSimResultVM>;
}

interface Window {
  /**
   * 运行时每个窗口只有其中一个面（由加载的 preload 决定）：
   * app.ts 在模块顶部收窄为 MainApi，overlay.ts 收窄为 OverlayApi。
   */
  api: MainApi | OverlayApi;
}
