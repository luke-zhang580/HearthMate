export interface CardVM {
  cardId: string;
  dbfId?: number;
  name: string;
  cost: number;
  rarity?: string;
  initial: number;
  remaining: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

export interface CreatedCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

export interface SideboardGroupVM {
  ownerDbfId: number;
  ownerCardId: string;
  ownerName: string;
  cards: CardVM[];
}

export interface DeckVM {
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
}

/** 卡组分析结果（analyze-deck IPC / deckAnalysis.analyzeDeck） */
export interface DeckAnalysis {
  curve: number[];
  types: { minion: number; spell: number; weapon: number; location: number };
  rarity: { common: number; rare: number; epic: number; legendary: number };
  dust: number;
  runes: { blood: number; frost: number; unholy: number };
}

export interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

export interface OppHandCardVM {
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

export interface OppSummonedVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 创建者卡名（如「由 兽群呼唤 生成」），拿不到时为空 */
  creatorName?: string;
}

export interface OppVM {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: OppCardVM[];
  /** 衍生/召唤进场的牌（非从手牌打出：token/复活/从牌库拉出） */
  summoned: OppSummonedVM[];
  hand: OppHandCardVM[];
  mulliganCount: number;
  /** 导入的对手卡组剩余推算；未导入时为空数组 */
  deck: CardVM[];
  deckImported: boolean;
  /** 本地原型匹配结果（疑似套路） */
  archetype?: { name: string; matchedCount: number };
  /** 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填 */
  history?: { wins: number; losses: number };
}

export interface SecretCardVM {
  cardId: string;
  name: string;
  cost: number;
  possible: boolean;
}

export interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
}

export interface GraveCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  kind: 'died' | 'discarded' | 'milled';
}

/** 墓地机制池徽章（我方）：数量 + 前几张牌名供 title */
export interface GravePoolBadgeVM {
  count: number;
  names: string[];
}

export interface GravePoolsVM {
  resurrect: GravePoolBadgeVM;
  deathrattle: GravePoolBadgeVM;
  murloc: GravePoolBadgeVM;
}

export interface GraveVM {
  mine: GraveCardVM[];
  opp: GraveCardVM[];
  /** 我方机制池统计（可复活 / 亡语 / 鱼人） */
  pools?: GravePoolsVM;
}

export interface CardLiteVM {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
}

export interface DynamicRelatedVM {
  kind: 'sideboard' | 'affected';
  cards: CardLiteVM[];
  unknownCount?: number;
}

export interface CardDetailVM {
  card: CardLiteVM | null;
  /** 会产生这张牌的母卡（本卡为衍生物时） */
  parents: CardLiteVM[];
  /** 本卡产生的衍生物 / 相关卡 */
  related: CardLiteVM[];
  /** 官网金色卡图 */
  goldImage?: string;
  /** 对局动态关联：备牌区内容 / 受影响的牌 */
  dynamic?: DynamicRelatedVM | null;
}

export interface CountersVM {
  myFatigue: number;
  oppFatigue: number;
  myMinionsDied: number;
  oppMinionsDied: number;
  mySpellSchools: { school: string; count: number }[];
  oppSpellSchools: { school: string; count: number }[];
  myCardsDrawn: number;
}

/** 场上持续物：武器 / 任务进度 / 地标 */
export interface EffectVM {
  cardId: string;
  name: string;
  cost: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
}

export interface EffectsVM {
  mine: EffectVM[];
  opp: EffectVM[];
}

/** 酒馆战棋：阵容中的单张随从（含战斗属性；旧客户端可忽略新字段） */
export interface BgBoardCardVM {
  cardId: string;
  name: string;
  cost: number;
  atk?: number;
  health?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
}

/** 酒馆战棋：单次交手阵容快照 */
export interface BgBoardSnapVM {
  turn: number;
  cards: BgBoardCardVM[];
}

/** 酒馆战棋：单个英雄行 */
export interface BgHeroVM {
  heroCardId: string;
  name: string;
  health: number;
  armor: number;
  techLevel?: number;
  place?: number;
  isNextOpponent?: boolean;
  lastBoard?: BgBoardCardVM[];
  /** 与该英雄的交手阵容历史（最近若干次） */
  boards?: BgBoardSnapVM[];
  /** 该英雄已获得的饰品（若日志可见） */
  trinkets?: { cardId: string; name: string }[];
  /** Firestone 公开统计：场均名次（可选） */
  avgPlace?: number;
  /** Firestone 公开统计：前四率百分比 0–100（可选） */
  top4Pct?: number;
  /** @deprecated 使用 avgPlace */
  cloudAvgPlace?: number;
  /** @deprecated 使用 top4Pct */
  cloudTop4?: number;
}

/** 酒馆战棋面板；非战棋对局为 null */
export interface BgVM {
  heroes: BgHeroVM[];
  /** 上次战斗开始时我方场上随从快照 */
  myCombatBoard?: BgBoardSnapVM;
  /**
   * 本地战斗模拟胜率（百分比 0–100 取整）；关闭设置或数据不足时为 null/缺省。
   * 简化估算，非完整 Bob's Buddy。
   */
  simResult?: { win: number; tie: number; loss: number; engine?: 'pro' | 'basic' } | null;
  /** 模拟用酒馆等级（我方 / 对手），供悬浮层重摆 IPC */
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
}

/** 战棋随从池浏览器；非战棋对局为 null */
export interface BgPoolVM {
  tiers: { tier: number; minions: { cardId: string; name: string; races: string[] }[] }[];
}

export interface GameVM {
  inGame: boolean;
  turn: number;
  myTurn: boolean;
  gameType?: string;
  formatType?: string;
  myClass?: string;
  result?: string;
  /** 当前回合开始墙钟时间（epoch ms）；catchup / 非对局时 undefined */
  turnStartedAt?: number;
  myThinkSec: number;
  oppThinkSec: number;
}

export interface HsVM {
  hsPath?: string;
  logsDir?: string;
  scene?: string;
  processRunning: boolean;
  logConfigChanged?: boolean;
  /** 检测到的新版本号（如 v1.2.3）；无更新时为 undefined */
  updateAvailable?: string;
  /** OBS WebSocket 是否已连接（Identified） */
  obsConnected?: boolean;
  /** Twitch IRC 机器人是否已连接 */
  twitchConnected?: boolean;
  /** OBS 浏览器源地址（如 http://127.0.0.1:9666/deck）；启动失败时为 undefined */
  httpOverlayUrl?: string;
  /** Firestone 公开统计最近成功更新时间（epoch ms）；未启用或尚无数据时缺省 */
  cloudStatsUpdatedAt?: number;
  /** 实验性只读内存侧车状态；未启用时缺省 */
  memReader?: {
    attached: boolean;
    scene?: number;
    rank?: string;
    bgRating?: number;
    error?: string;
  };
}

export interface CardsDbVM {
  status: 'idle' | 'downloading' | 'ready' | 'error';
  locale: string;
  count: number;
  error?: string;
}

export interface OverlayPos {
  x: number;
  y: number;
}

export interface OverlaySize {
  w: number;
  h: number;
}

/** 独立面板窗口的位置与尺寸；x/y=-1 表示居中偏移 */
export interface ExtraWinBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface AppSettings {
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
  /** 悬浮层模块：墓地 */
  showGrave: boolean;
  /** 悬浮层模块：回合计时 / 思考时间 */
  showTimer: boolean;
  /** 悬浮层模块：对手牌库推算 */
  showOppDeckGuess: boolean;
  /** 悬浮层模块：场上持续物（武器/任务/地标） */
  showEffects: boolean;
  /** 悬浮层模块：酒馆战棋面板 */
  showBgPanel: boolean;
  /** 战棋本地战斗模拟（简化 Bob's Buddy 估算） */
  showBgSim: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: OverlayPos;
  overlayPosOpp: OverlayPos;
  /** 战棋面板位置；{-1,-1} 表示用默认角落 */
  overlayPosBg: OverlayPos;
  /** 对手手牌标记条位置 */
  overlayPosHandMarks: OverlayPos;
  overlaySizeDeck: OverlaySize;
  overlaySizeOpp: OverlaySize;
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
  extraWinDeckBounds: ExtraWinBounds;
  /** 对手独立窗口 bounds */
  extraWinOppBounds: ExtraWinBounds;
  /** 对局自动联动 OBS 录制（obs-websocket v5） */
  obsEnabled: boolean;
  /** OBS WebSocket 地址 */
  obsUrl: string;
  /** OBS WebSocket 密码（可空） */
  obsPassword: string;
  /** 我方回合开始时播放轻提示音 */
  turnSound: boolean;
  /** 回合提示音量 0.1-1 */
  turnSoundVolume: number;
  /** Twitch 聊天机器人开关 */
  twitchEnabled: boolean;
  /** Twitch 频道名（不含 #） */
  twitchChannel: string;
  /** Twitch OAuth token（明文存本地 settings.json） */
  twitchOauth: string;
  /** OBS 浏览器源 HTTP 服务开关 */
  httpOverlayEnabled: boolean;
  /** OBS 浏览器源监听端口（仅 127.0.0.1） */
  httpOverlayPort: number;
  /** 联网拉取 Firestone 公开环境统计（默认关闭） */
  cloudStatsEnabled: boolean;
  /**
   * 实验性只读内存侧车（unityspy 风格）。
   * 只读进程内存、不注入、不修改游戏；默认关闭。
   */
  memoryReaderEnabled: boolean;
}

/** 对局中打出的牌（写入战绩时已解析好 name） */
export interface MatchPlayedCard {
  cardId: string;
  name: string;
  count: number;
}

export interface MatchRecord {
  ts: number;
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
  /** 用户笔记（文字版战斗回顾） */
  note?: string;
  /** 战棋：我方最终名次（1–8）；非战棋或缺省时不填 */
  bgPlace?: number;
  /** 战棋：我方英雄 cardId */
  bgHeroCardId?: string;
  /** 战棋：我方英雄名（cardsDb 解析） */
  bgHeroName?: string;
}

export interface AppState {
  lang: string;
  i18n: Record<string, string>;
  settings: AppSettings;
  hs: HsVM;
  cardsDb: CardsDbVM;
  deck: DeckVM | null;
  opp: OppVM;
  game: GameVM;
  secrets: SecretVM | null;
  grave: GraveVM | null;
  counters: CountersVM | null;
  effects: EffectsVM | null;
  bg: BgVM | null;
  bgPool: BgPoolVM | null;
  /**
   * 本地 meta 卡牌表现（胜率 / 调度留牌）；无数据时为 null，悬浮层自动隐藏。
   * 来自用户目录或内置 data/meta-stats.json。
   */
  metaStats: Record<string, { wr?: number; mullKeep?: number; mullWr?: number }> | null;
  /**
   * Firestone 公开云端统计摘要；未启用或无数据时为 null。
   * archetypes: 原型名 → 环境胜率（0–100）。
   */
  cloud: { archetypes?: Record<string, number> } | null;
}
