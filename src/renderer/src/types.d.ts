interface CardVM {
  cardId: string;
  dbfId?: number;
  name: string;
  cost: number;
  rarity?: string;
  initial: number;
  remaining: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
  holdChance?: number;
}

interface CreatedCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

interface SideboardGroupVM {
  ownerDbfId: number;
  ownerCardId: string;
  ownerName: string;
  cards: CardVM[];
}

interface DeckVM {
  name: string;
  source: 'auto' | 'manual' | 'none';
  code?: string;
  totalRemaining: number;
  handSize: number;
  cards: CardVM[];
  createdCards: CreatedCardVM[];
  /** 牌库中身份未知的牌数（裂魂者敌方复制、隐藏洗入等） */
  unknownCount: number;
  /** 备牌区（乐队经理 ETC / 千变机甲）分组 */
  sideboards: SideboardGroupVM[];
  /** 调度期我方当前手牌（inGame 且 turn≤1），换牌后实时更新 */
  mulliganHand?: { cardId: string; name: string; cost: number }[];
  /** DK 符文需求（血/霜/邪，总计≤3）；非 DK 卡组缺省 */
  runes?: { blood: number; frost: number; unholy: number };
}

interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

interface OppHandCardVM {
  turn: number;
  origin: 'start' | 'drawn' | 'created';
  /** 实际手牌左右位置（ZONE_POSITION，1 起） */
  pos?: number;
  cardId?: string;
  name?: string;
  cost?: number;
  /** 生成该牌的创建者卡牌 id（来自日志 CREATOR） */
  creatorCardId?: string;
  creatorName?: string;
}

interface OppSummonedVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 创建者卡名（如「由 兽群呼唤 生成」） */
  creatorName?: string;
}

interface OppVM {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: OppCardVM[];
  /** 衍生/召唤进场的牌（非从手牌打出） */
  summoned: OppSummonedVM[];
  hand: OppHandCardVM[];
  mulliganCount: number;
  deck: CardVM[];
  deckImported: boolean;
  deckModelReliable: boolean;
  holdModelReliable: boolean;
  holdUnknownHand: number;
  holdPool: number;
  /** 本地原型匹配结果（疑似套路） */
  archetype?: { name: string; matchedCount: number };
  /** 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填 */
  history?: { wins: number; losses: number };
}

interface GameVM {
  inGame: boolean;
  turn: number;
  myTurn: boolean;
  gameType?: string;
  formatType?: string;
  myClass?: string;
  result?: string;
  turnStartedAt?: number;
  myThinkSec: number;
  oppThinkSec: number;
}

interface AppSettings {
  lang: 'zh-CN' | 'en-US';
  overlayEnabled: boolean;
  overlayPreview: boolean;
  overlayScale: number;
  overlayOpacity: number;
  /** 悬浮层根字号缩放（相对 13px，范围约 0.85–1.3） */
  overlayFontScale: number;
  clickThroughLocked: boolean;
  showOpponentPanel: boolean;
  /** 悬浮层模块：奥秘助手 */
  showSecrets: boolean;
  /** 悬浮层模块：对手手牌 chips */
  showOppHand: boolean;
  /** 游戏画面顶部的对手手牌标记条 */
  showOppHandMarks: boolean;
  /** 悬浮层模块：机制计数器 */
  showCounters: boolean;
  /** 各计数器双方 Auto/Always/Never */
  counterModes?: Record<string, { mine?: 'auto' | 'always' | 'never'; opp?: 'auto' | 'always' | 'never' }>;
  /** 悬浮层模块：墓地 */
  showGrave: boolean;
  /** 悬浮层模块：回合计时 / 思考时间 */
  showTimer: boolean;
  /** 悬浮层模块：对手牌库推算 */
  showOppDeckGuess: boolean;
  /** 悬浮层模块：场上持续物（武器/任务/地标） */
  showEffects: boolean;
  /** 悬浮层模块：场上随从入场序（亡语顺序参考；构筑） */
  showPlayOrder: boolean;
  /** 悬浮层模块：酒馆战棋面板 */
  showBgPanel: boolean;
  /** 战棋本地战斗模拟（简化估算） */
  showBgSim: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: { x: number; y: number };
  overlayPosOpp: { x: number; y: number };
  /** 战棋面板位置；{-1,-1} 表示用默认角落 */
  overlayPosBg: { x: number; y: number };
  overlayPosArena: { x: number; y: number };
  /** 对手手牌标记条位置 */
  overlayPosHandMarks: { x: number; y: number };
  overlaySizeDeck: { w: number; h: number };
  overlaySizeOpp: { w: number; h: number };
  /** 我方回合开始时任务栏闪烁提醒 */
  notifyTurnFlash: boolean;
  /** 切换悬浮层的全局热键；空字符串=禁用 */
  hotkeyToggleOverlay: string;
  /** 关闭主窗口时最小化到托盘而非退出 */
  minimizeToTray: boolean;
  /** 开机自启 */
  autoLaunch: boolean;
  /** 监听剪贴板中的卡组码 */
  clipboardWatch: boolean;
  /** 启动后检查 GitHub Releases 更新 */
  checkUpdates: boolean;
  /** HDT 式独立面板窗口（双屏）；开启时隐藏全屏悬浮层 */
  extraWindows: boolean;
  /** 我方卡组独立窗口 bounds */
  extraWinDeckBounds: { x: number; y: number; w: number; h: number };
  /** 对手独立窗口 bounds */
  extraWinOppBounds: { x: number; y: number; w: number; h: number };
  /** 对局自动联动 OBS 录制 */
  obsEnabled: boolean;
  /** OBS WebSocket 地址 */
  obsUrl: string;
  /** OBS WebSocket 密码 */
  obsPassword: string;
  /** 我方回合开始时播放轻提示音 */
  turnSound: boolean;
  /** 回合提示音量 0.1-1 */
  turnSoundVolume: number;
  /** Twitch 聊天机器人开关 */
  twitchEnabled: boolean;
  /** Twitch 频道名（不含 #） */
  twitchChannel: string;
  /** Twitch 机器人登录名；空则回退频道名 */
  twitchNick: string;
  /** Twitch OAuth token（明文存本地 settings.json） */
  twitchOauth: string;
  /** OBS 浏览器源 HTTP 服务开关 */
  httpOverlayEnabled: boolean;
  /** OBS 浏览器源监听端口（仅 127.0.0.1） */
  httpOverlayPort: number;
  /** 联网拉取 Firestone 公开环境统计（默认关闭） */
  cloudStatsEnabled: boolean;
  constructedRank: 'legend-diamond' | 'legend';
  constructedTime: 'last-patch' | 'past-seven' | 'past-three';
  bgMmrSlice: 'mmr-100';
  bgTimeSlice: 'last-patch' | 'past-seven' | 'past-three';
  /**
   * 实验性只读内存侧车（unityspy 风格）。
   * 只读进程内存、不注入、不修改游戏；默认关闭。
   */
  memoryReaderEnabled: boolean;
  /** 好友对战计入战绩（默认 true） */
  recordFriendlyMatches: boolean;
  /** 主播模式：游戏画面内对手名遮罩 + 对手名输出脱敏 */
  streamerMode: boolean;
  /** 主播遮罩整局常驻；false = 仅对局开始约 20 秒 */
  streamerMaskAlways: boolean;
  /** 主播遮罩位置（屏幕比例 0–1）；{-1,-1} 未设 */
  overlayPosStreamerMask: { x: number; y: number };
  /** 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 未设 */
  overlayPosStreamerMaskBg: { x: number; y: number };
}

interface SecretCardVM {
  cardId: string;
  name: string;
  cost: number;
  possible: boolean;
}

interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
}

interface GraveCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  kind: 'died' | 'discarded' | 'milled';
}

interface GravePoolCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

interface GravePoolBadgeVM {
  count: number;
  names: string[];
  cards?: GravePoolCardVM[];
}

interface GravePoolsVM {
  resurrect: GravePoolBadgeVM;
  deathrattle: GravePoolBadgeVM;
  murloc: GravePoolBadgeVM;
}

interface GraveVM {
  mine: GraveCardVM[];
  opp: GraveCardVM[];
  pools?: GravePoolsVM;
}

interface BoardMinionVM {
  entityId: number;
  cardId: string;
  name: string;
  cost: number;
  playIndex: number;
}

interface BoardVM {
  mine: BoardMinionVM[];
  opp: BoardMinionVM[];
}

interface CountersVM {
  myFatigue: number;
  oppFatigue: number;
  myMinionsDied: number;
  oppMinionsDied: number;
  mySpellSchools: { school: string; count: number }[];
  oppSpellSchools: { school: string; count: number }[];
  myCardsDrawn: number;
  oppCardsDrawn?: number;
  myBoardAtk: number;
  oppBoardAtk: number;
  myCardsPlayedThisTurn: number;
  oppCardsPlayedThisTurn?: number;
  myCorpses?: number;
  oppCorpses?: number;
  myCorpsesSpent?: number;
  oppCorpsesSpent?: number;
  myExcavate?: number;
  oppExcavate?: number;
  myDragonsPlayed?: number;
  oppDragonsPlayed?: number;
  myMaxResources?: number;
  oppMaxResources?: number;
  myDragonsSynergy?: boolean;
  oppDragonsSynergy?: boolean;
  myExcavateSynergy?: boolean;
  oppExcavateSynergy?: boolean;
  myCorpsesSynergy?: boolean;
  oppCorpsesSynergy?: boolean;
  mySchoolsSynergy?: boolean;
  oppSchoolsSynergy?: boolean;
}

/** 场上持续物：武器 / 任务进度 / 地标 */
interface EffectVM {
  cardId: string;
  name: string;
  cost: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
}

interface EffectsVM {
  mine: EffectVM[];
  opp: EffectVM[];
}

/** 酒馆战棋：阵容中的单张随从（含战斗属性） */
interface BgBoardCardVM {
  cardId: string;
  name: string;
  cost: number;
  atk?: number;
  health?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  /** 真实酒馆等级（缺失时消费端回退 cost） */
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
}

/** simulate-bg-battle IPC 的随从载荷（与主进程 SimMinion 契约一致） */
interface SimPayloadMinion {
  cardId: string;
  atk: number;
  health: number;
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
}

/** 酒馆战棋：单次交手阵容快照 */
interface BgBoardSnapVM {
  turn: number;
  cards: BgBoardCardVM[];
}

interface BgDuoBoardVM {
  playerId: number;
  heroCardId?: string;
  heroName?: string;
  board: BgBoardSnapVM;
}

interface BgSimResultVM {
  win: number;
  tie: number;
  loss: number;
  unknown?: number;
  engine?: 'pro' | 'basic';
  avgDamageDealt?: number;
  minDamageDealt?: number;
  maxDamageDealt?: number;
  avgDamageTaken?: number;
  minDamageTaken?: number;
  maxDamageTaken?: number;
  damageRangeKind?: 'min-max' | 'p10-p90';
  lethalFor?: number;
  lethalAgainst?: number;
}

/** 酒馆战棋：单个英雄行 */
interface BgHeroVM {
  heroCardId: string;
  name: string;
  health: number;
  armor: number;
  techLevel?: number;
  place?: number;
  isMine?: boolean;
  isNextOpponent?: boolean;
  isLastCombatOpponent?: boolean;
  lastBoard?: BgBoardCardVM[];
  /** 与该英雄的交手阵容历史（最近若干次） */
  boards?: BgBoardSnapVM[];
  /** 该英雄已获得的饰品（若日志可见） */
  trinkets?: { cardId: string; name: string }[];
  /** 酒馆升级时机（等级升高时的回合） */
  tierUps?: { tier: number; turn: number }[];
  /** Firestone 公开统计：场均名次（可选） */
  avgPlace?: number;
  /** Firestone 公开统计：前四率百分比 0–100（可选） */
  top4Pct?: number;
  /** Firestone 公开统计样本量 */
  cloudN?: number;
  /** @deprecated 使用 avgPlace */
  cloudAvgPlace?: number;
  /** @deprecated 使用 top4Pct */
  cloudTop4?: number;
}

/** 酒馆战棋面板；非战棋对局为 null */
interface BgVM {
  heroes: BgHeroVM[];
  /** 上次战斗开始时我方场上随从快照 */
  myCombatBoard?: BgBoardSnapVM;
  duoBoards?: { myTeammate?: BgDuoBoardVM; oppTeammate?: BgDuoBoardVM };
  /** 本地战斗模拟胜率（百分比 0–100）；不足或关闭时为 null */
  simResult?: BgSimResultVM | null;
  simUnsupportedReason?: 'duo' | 'trinket' | 'dark-gift';
  simContext?: { currentTurn: number; numberOfPlayersAlive: number };
  /** 模拟用酒馆等级（我方 / 对手） */
  simTiers?: { mine: number; opp: number };
  /** 本局异常（开局进入 PLAY/SETASIDE 的异常实体） */
  anomaly?: { cardId: string; name: string };
  /** 我方已获得饰品 */
  myTrinkets?: { cardId: string; name: string }[];
  /**
   * 本局已见随从种族集合（渐进近似：日志无可靠「可用种族」tag 时，
   * 从本局出现过的随从卡 races 推导）。
   */
  seenRaces?: string[];
  /** 差一张三连（场+手，不含商店） */
  triplesNear?: { cardId: string; name: string }[];
}

/** 战棋随从池浏览器；非战棋对局为 null */
interface BgPoolVM {
  tiers: { tier: number; minions: { cardId: string; name: string; races: string[] }[] }[];
}

interface CardLiteVM {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  attack?: number;
  health?: number;
  mechanics?: string[];
}

interface DynamicRelatedVM {
  kind: 'sideboard' | 'affected' | 'drawpool' | 'oracle' | 'genpool';
  oracleKind?: 'tess' | 'mixtape' | 'held3' | 'fizzle' | 'macaw';
  cards: CardLiteVM[];
  unknownCount?: number;
  costBuckets?: Record<string, number>;
  poolSource?:
    | 'collectible'
    | 'deck'
    | 'hand'
    | 'died'
    | 'oppDied'
    | 'oppDeck'
    | 'oppClass'
    | 'played'
    | 'oppPlayed'
    | 'discarded';
  branches?: { label: string; cards: CardLiteVM[]; costBuckets: Record<string, number> }[];
}

interface CardDetailVM {
  card: CardLiteVM | null;
  /** 会产生这张牌的母卡（本卡为衍生物时） */
  parents: CardLiteVM[];
  /** 本卡产生的衍生物 / 相关卡 */
  related: CardLiteVM[];
  /** 官网金色卡图（请求时带 premium=1 且官网有图时返回） */
  goldImage?: string;
  /** 对局动态关联：备牌区内容 / 受影响的牌 */
  dynamic?: DynamicRelatedVM | null;
}

interface MatchPlayedCard {
  cardId: string;
  name: string;
  count: number;
}

interface MatchTimelinePlay {
  turn: number;
  side: 'me' | 'opp';
  cardId: string;
  name: string;
}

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
}

interface MatchSummaryBucket {
  w: number;
  l: number;
  tied: number;
  total: number;
}

interface MatchSummary extends MatchSummaryBucket {
  byClass: Record<string, MatchSummaryBucket>;
  vsClass: Record<string, MatchSummaryBucket>;
  months: Record<string, MatchSummaryBucket>;
  byDeck: Record<string, MatchSummaryBucket>;
  facets: { gameTypes: string[]; myClasses: string[] };
  firstTs?: number;
  lastTs?: number;
  streak?: { result: 'WON' | 'LOST'; count: number };
  bg: {
    games: number;
    placeN: number;
    placeSum: number;
    top4: number;
    top1: number;
    heroes: Record<
      string,
      { name: string; games: number; placeN: number; placeSum: number; top4: number; top1: number }
    >;
  };
}

interface SavedDeck {
  id: string;
  name: string;
  code: string;
  klass?: string;
  tags: string[];
  notes: string;
  createdAt: number;
  updatedAt: number;
}

/** 卡组分析结果（analyzeDeck IPC） */
interface DeckAnalysis {
  curve: number[];
  types: { minion: number; spell: number; weapon: number; location: number };
  rarity: { common: number; rare: number; epic: number; legendary: number };
  dust: number;
  runes: { blood: number; frost: number; unholy: number };
}

interface ArenaOfferCardVM {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrKind?: 'deck' | 'drawn';
  n?: number;
  pickRate?: number;
  offeredN?: number;
  wrLowerBound?: number;
  deckAdj?: number;
  rankScore?: number;
  recommended?: boolean;
  synergies?: string[];
}

interface ArenaOfferVM {
  cards: ArenaOfferCardVM[];
  source: 'memory';
  statsMode?: 'normal' | 'underground';
}

interface ArenaPickVM {
  cardId: string;
  name: string;
  cost: number;
  /** Firestone 公开抽牌胜率 0–100（进行中 run 且数据可用时） */
  wr?: number;
  wrN?: number;
  wrKind?: 'deck' | 'drawn';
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

interface AppState {
  /** 单调递增序号：preload/渲染端据此丢弃乱序到达的旧快照 */
  seq: number;
  arenaRevision: number;
  matchesRevision: number;
  lang: string;
  i18n: Record<string, string>;
  settings: AppSettings;
  hs: {
    appVersion?: string;
    hsPath?: string;
    logsDir?: string;
    scene?: string;
    processRunning: boolean;
    processDetectionError?: boolean;
    logConfigChanged?: boolean;
    logConfigError?: string;
    /** 检测到的新版本号（如 v1.2.3）；无更新时为 undefined */
    updateAvailable?: string;
    /** 更新源是否已配置（未配置时更新检查不可用） */
    updateSourceConfigured: boolean;
    /** OBS WebSocket 是否已连接 */
    obsConnected?: boolean;
    extraDeckWindowReady?: boolean;
    /** Twitch IRC 机器人是否已连接 */
    twitchConnected?: boolean;
    /** OBS 浏览器源 HTTP 服务是否就绪；地址经 getHttpOverlayUrl 拉取 */
    httpOverlayReady?: boolean;
    /** Firestone 公开统计最近成功更新时间（epoch ms） */
    cloudStatsUpdatedAt?: number;
    /** 实验性只读内存侧车状态；未启用时缺省 */
    memReader?: {
      attached: boolean;
      scene?: number;
      rank?: string;
      bgRating?: number;
      arenaChoices?: string[];
      error?: string;
    };
    arenaOffer?: ArenaOfferVM;
  };
  cardsDb: {
    status: 'idle' | 'downloading' | 'ready' | 'error';
    locale: string;
    count: number;
    error?: string;
    relatedError?: { message: string; page?: number; attempts?: number };
  };
  deck: DeckVM | null;
  opp: OppVM;
  game: GameVM;
  secrets: SecretVM | null;
  grave: GraveVM | null;
  board: BoardVM | null;
  counters: CountersVM | null;
  effects: EffectsVM | null;
  bg: BgVM | null;
  bgPool: BgPoolVM | null;
  /** 本地 meta 卡牌表现；无数据时为 null */
  metaStats: Record<
    string,
    {
      wr?: number;
      mullKeep?: number;
      mullWr?: number;
      wrN?: number;
      mullKeepN?: number;
      mullWrN?: number;
      wrReliable?: boolean;
      mullKeepReliable?: boolean;
      mullWrReliable?: boolean;
    }
  > | null;
  metaStatsSources: Record<
    string,
    {
      wr?: 'sample' | 'local' | 'cloud';
      mullKeep?: 'sample' | 'local' | 'cloud';
      mullWr?: 'sample' | 'local' | 'cloud';
    }
  > | null;
  /** metaStats 来自内置演示样本时为 true：UI 标注「示例数据」且不给留换建议 */
  metaStatsSample: boolean;
  /** Firestone 云端统计；未启用或无数据时为 null */
  cloud: {
    archetypes?: Record<string, { wr: number; n: number }>;
    constructed?: {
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
      coinPlay?: 'coin' | 'play';
      opponentClass?: string;
    };
  } | null;
}

interface Window {
  api: {
    getState(): Promise<AppState>;
    rendererReady(): void;
    /** 订阅状态推送；返回 unsubscribe（与 preload 实现一致，现有调用可忽略返回值） */
    onState(cb: (s: AppState) => void): () => void;
    setLang(lang: string): Promise<void>;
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
    }): Promise<{ records: MatchRecord[]; total: number }>;
    getMatchSummary(query: {
      gameType?: string;
      myClass?: string;
      result?: string;
    }): Promise<MatchSummary>;
    getArenaRuns(): Promise<ArenaRunVM[]>;
    setArenaMode(runId: string, mode: 'normal' | 'underground'): Promise<boolean>;
    setMatchNote(key: string, note: string): Promise<boolean>;
    exportMatchesCsv(): Promise<{ ok: boolean; path?: string; error?: string }>;
    backupData(): Promise<{ ok: boolean; copied: string[]; path?: string; error?: string }>;
    /** 保存并复制战绩分享图（dataURL → PNG） */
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
    openLogsDir(): Promise<{ ok: boolean }>;
    /** OBS 浏览器源地址；服务未就绪/启动失败时为 null（仅主窗 preload 暴露） */
    getHttpOverlayUrl(): Promise<string | null>;
    rotateHttpOverlayToken(): Promise<{ ok: boolean; url?: string | null; error?: string | null }>;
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
    }): Promise<BgSimResultVM>;
    /** 剪贴板检测到卡组码时回调；返回 unsubscribe（与 preload 实现一致） */
    onClipboardDeck(cb: (code: string) => void): () => void;
  };
}
