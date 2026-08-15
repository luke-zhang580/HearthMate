import type { CounterModes } from './hs/specialCounters';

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
  /** 导入对手卡组且持有模型可信时：至少一张在手的百分比 */
  holdChance?: number;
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
  /** 调度期我方当前手牌（inGame 且 turn≤1），换牌后实时更新 */
  mulliganHand?: { cardId: string; name: string; cost: number }[];
  /**
   * 死亡骑士符文槽：卡组内各卡 runeCost 的分量最大值（备牌区一并计入；
   * 合法卡组三系总和 ≤3）。非 DK / 无符文卡时缺省。
   */
  runes?: { blood: number; frost: number; unholy: number };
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
  /** 未知身份离库挂账为零时，remaining/deckCount 才可解释为下一抽概率。 */
  deckModelReliable: boolean;
  /**
   * remaining 总和 = 物理牌库 + 未知来源（非生成）手牌、且无污染时，
   * 才可解释为「至少一张在手」超几何概率。生成牌未知槽不计入分子分母。
   */
  holdModelReliable: boolean;
  /** 持有模型用的未知来源手牌张数；不可信时为 0 */
  holdUnknownHand: number;
  /** 持有模型未结算池（remaining 总和）；不可信时为 0 */
  holdPool: number;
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

export interface GravePoolCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

/** 墓地机制池徽章（我方）：数量 + 前几张牌名供 title；cards 供专用列表 */
export interface GravePoolBadgeVM {
  count: number;
  names: string[];
  cards?: GravePoolCardVM[];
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

/** 场上随从（入场序号 = 亡语触发顺序近似） */
export interface BoardMinionVM {
  entityId: number;
  cardId: string;
  name: string;
  cost: number;
  playIndex: number;
}

export interface BoardVM {
  mine: BoardMinionVM[];
  opp: BoardMinionVM[];
}

export interface CardLiteVM {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  attack?: number;
  health?: number;
  mechanics?: string[];
}

export interface DynamicRelatedVM {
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
  oppCardsDrawn: number;
  /** 双方场上随从总攻击力（不含英雄） */
  myBoardAtk: number;
  oppBoardAtk: number;
  /** 我方本回合已打出的牌数（PLAY 块内；抄袭/捕鼠同源） */
  myCardsPlayedThisTurn: number;
  oppCardsPlayedThisTurn: number;
  myCorpses: number;
  oppCorpses: number;
  myCorpsesSpent: number;
  oppCorpsesSpent: number;
  myExcavate: number;
  oppExcavate: number;
  myDragonsPlayed: number;
  oppDragonsPlayed: number;
  myMaxResources: number;
  oppMaxResources: number;
  /** 卡组含已核实龙协同卡（Kazakusan / Zarimi） */
  myDragonsSynergy?: boolean;
  /** 对手已打出或已导入卡组含龙协同卡，不按职业猜测 */
  oppDragonsSynergy?: boolean;
  /** 卡组含已核实挖掘协同卡 */
  myExcavateSynergy?: boolean;
  /** 对手已打出或已导入卡组含挖掘协同卡 */
  oppExcavateSynergy?: boolean;
  /** 卡组含已核实非 DK 尸体协同卡（Bygone Echoes）；DK 仍按职业 Auto */
  myCorpsesSynergy?: boolean;
  oppCorpsesSynergy?: boolean;
  /** 卡组含已核实学派协同卡（本局已施放学系） */
  mySchoolsSynergy?: boolean;
  oppSchoolsSynergy?: boolean;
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
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  /** 酒馆等级（CardsDb techLevel）；供战斗模拟器估算英雄伤害 */
  techLevel?: number;
  /** 顺劈（战斗 tag CLEAVE） */
  cleave?: boolean;
  /** 超级风怒（战斗 tag MEGA_WINDFURY） */
  megaWindfury?: boolean;
}

/** 酒馆战棋：单次交手阵容快照 */
export interface BgBoardSnapVM {
  turn: number;
  cards: BgBoardCardVM[];
}

export interface BgDuoBoardVM {
  playerId: number;
  heroCardId?: string;
  heroName?: string;
  board: BgBoardSnapVM;
}

/** 战棋模拟展示摘要；伤害/致死字段仅在上下文可靠时出现。 */
export interface BgSimResultVM {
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
export interface BgHeroVM {
  heroCardId: string;
  name: string;
  health: number;
  armor: number;
  techLevel?: number;
  place?: number;
  /** 当前本地玩家；用于重摆时选择正确英雄/等级/生命 */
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
export interface BgVM {
  heroes: BgHeroVM[];
  /** 上次战斗开始时我方场上随从快照 */
  myCombatBoard?: BgBoardSnapVM;
  /** Duo 队友与对方队友的冻结盘面；缺日志证据时对应字段缺省。 */
  duoBoards?: { myTeammate?: BgDuoBoardVM; oppTeammate?: BgDuoBoardVM };
  /**
   * 本地战斗模拟胜率（百分比 0–100 取整）；关闭设置或数据不足时为 null/缺省。
   * 简化估算，非完整 Bob's Buddy。
   */
  simResult?: BgSimResultVM | null;
  /** 当前模拟器不能可靠覆盖的模式；存在时禁止自动模拟与手动重摆。 */
  simUnsupportedReason?: 'duo' | 'trinket' | 'dark-gift';
  /** 伤害上限所需上下文；缺省时致死率必须隐藏。 */
  simContext?: { currentTurn: number; numberOfPlayersAlive: number };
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
  /**
   * 差一张三连（场+手，不含商店）。同 base cardId 恰好 2 只非金色随从。
   * 战斗收集中冻结为上一快照。
   */
  triplesNear?: { cardId: string; name: string }[];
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
  /** 开局先后手：coin=后手，play=先手；调度窗口未看全手牌时缺省，不猜 */
  coinPlay?: 'coin' | 'play';
}

export interface HsVM {
  appVersion?: string;
  hsPath?: string;
  logsDir?: string;
  scene?: string;
  processRunning: boolean;
  /** 进程探测失败（权限/WMI 等）；成功探测后清掉 */
  processDetectionError?: boolean;
  logConfigChanged?: boolean;
  logConfigError?: string;
  /** 检测到的新版本号（如 v1.2.3）；无更新时为 undefined */
  updateAvailable?: string;
  /** 更新源（UPDATE_REPO）是否已配置；false 时更新检查为禁用态 */
  updateSourceConfigured: boolean;
  /** OBS WebSocket 是否已连接（Identified） */
  obsConnected?: boolean;
  extraDeckWindowReady?: boolean;
  /** Twitch IRC 机器人是否已连接 */
  twitchConnected?: boolean;
  /**
   * OBS 浏览器源 HTTP 服务是否已就绪：undefined=功能关闭 / false=启动失败或尚未监听 /
   * true=已监听。带 token 的完整地址不再随 state 广播，主窗口经 getHttpOverlayUrl() 按需获取。
   */
  httpOverlayReady?: boolean;
  /** Firestone 数据源自报更新时间（epoch ms）；未提供时缺省，不能用抓取时间冒充 */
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
  /** 竞技场当前三选一评分；无可靠候选时缺省 */
  arenaOffer?: import('./arenaPickScore').ArenaOfferVM;
}

export interface CardsDbVM {
  status: 'idle' | 'downloading' | 'ready' | 'error';
  locale: string;
  count: number;
  error?: string;
  /** 最近一次衍生关系刷新失败（页码/次数）；成功或从未失败时缺省 */
  relatedError?: { message: string; page?: number; attempts?: number };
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
  /** 各计数器双方 Auto/Always/Never；缺省全 auto */
  counterModes: CounterModes;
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
  /** 战棋本地战斗模拟（简化 Bob's Buddy 估算） */
  showBgSim: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: OverlayPos;
  overlayPosOpp: OverlayPos;
  /** 战棋面板位置；{-1,-1} 表示用默认角落 */
  overlayPosBg: OverlayPos;
  /** 竞技场逐 pick 评分面板位置 */
  overlayPosArena: OverlayPos;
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
  /** 好友挑战（GT_VS_FRIEND）对局是否计入战绩；默认记录 */
  recordFriendlyMatches: boolean;
  /** HDT 式独立面板窗口（双屏）；开启时隐藏全屏悬浮层（主播模式遮罩除外） */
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
  /**
   * Twitch 机器人登录名。空则回退为频道名。
   * bot 账号与频道不同名时必须填写，否则 IRC NICK 对不上 Token。
   */
  twitchNick: string;
  /** Twitch OAuth token（明文存本地 settings.json） */
  twitchOauth: string;
  /** OBS 浏览器源 HTTP 服务开关 */
  httpOverlayEnabled: boolean;
  /** OBS 浏览器源监听端口（仅 127.0.0.1） */
  httpOverlayPort: number;
  /** 联网拉取 Firestone 公开环境统计（默认关闭） */
  cloudStatsEnabled: boolean;
  /** 构筑云统计段位切片（白名单） */
  constructedRank: 'legend-diamond' | 'legend';
  /** 构筑云统计时间窗（白名单） */
  constructedTime: 'last-patch' | 'past-seven' | 'past-three';
  /** 战棋英雄统计 MMR 切片（白名单） */
  bgMmrSlice: 'mmr-100';
  /** 战棋英雄统计时间窗（白名单） */
  bgTimeSlice: 'last-patch' | 'past-seven' | 'past-three';
  /**
   * 实验性只读内存侧车（unityspy 风格）。
   * 只读进程内存、不注入、不修改游戏；默认关闭。
   */
  memoryReaderEnabled: boolean;
  /**
   * 主播模式：悬浮层在游戏画面对手名位置盖不透明遮罩贴片，
   * 并对广播 state / 战绩 IPC 中的对手名脱敏（底层存储不动）。
   */
  streamerMode: boolean;
  /** 主播遮罩整局常驻；false = 仅对局开始约 20 秒（覆盖 VS 加载画面时段） */
  streamerMaskAlways: boolean;
  /** 主播遮罩位置（屏幕比例 0–1，分辨率无关）；{-1,-1} 表示用默认位置 */
  overlayPosStreamerMask: OverlayPos;
  /** 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 表示用默认位置 */
  overlayPosStreamerMaskBg: OverlayPos;
}

/** 对局中打出的牌（写入战绩时已解析好 name） */
export interface MatchPlayedCard {
  cardId: string;
  name: string;
  count: number;
}

/** 逐次打出（不是聚合计数）。旧记录可能缺失。 */
export interface MatchTimelinePlay {
  turn: number;
  side: 'me' | 'opp';
  cardId: string;
  name: string;
}

export interface MatchRecord {
  ts: number;
  /** 日志会话目录 + CREATE_GAME 时间组成的稳定键，用于冷启动追赶幂等。 */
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
  /** 构筑对局逐次打出；缺省表示旧记录未采集，空数组表示已采集但无打出 */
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

export interface AppState {
  /** 单调递增序号：preload/渲染端据此丢弃乱序到达的旧快照 */
  seq: number;
  arenaRevision: number;
  /** 战绩存储发生追加/补全时递增；包括启动 catchup，不依赖 game.result 边沿。 */
  matchesRevision: number;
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
  /** 场上随从入场序；无随从时 null */
  board: BoardVM | null;
  counters: CountersVM | null;
  effects: EffectsVM | null;
  bg: BgVM | null;
  bgPool: BgPoolVM | null;
  /**
   * 本地 meta 卡牌表现（胜率 / 调度留牌）；无数据时为 null，悬浮层自动隐藏。
   * 来自用户目录或内置 data/meta-stats.json。
   */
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
  /** 逐卡逐指标来源；部分云字段合并时用于正确标注保留的本地字段。 */
  metaStatsSources: Record<
    string,
    {
      wr?: 'sample' | 'local' | 'cloud';
      mullKeep?: 'sample' | 'local' | 'cloud';
      mullWr?: 'sample' | 'local' | 'cloud';
    }
  > | null;
  /** metaStats 来自内置演示样本时为 true：UI 须标注「示例数据」且不给留换建议 */
  metaStatsSample: boolean;
  /**
   * Firestone 公开云端统计摘要；未启用或无数据时为 null。
   * archetypes: 原型名 → 环境胜率（0–100）。
   */
  cloud: {
    archetypes?: Record<string, { wr: number; n: number }>;
    constructed?: {
      source: 'Firestone';
      format: string;
      rank: string;
      time: string;
      /** 数据源自报更新时间 */
      updatedAt?: number;
      /** 本地抓取/缓存时间，与数据源更新时间分开展示 */
      fetchedAt?: number;
      aggregate: boolean;
      archetypeId?: number;
      archetypeName?: string;
      matchedCards?: number;
      /** 命中单一原型后实际用上的先后手切片；未切或缺嵌套时缺省 */
      coinPlay?: 'coin' | 'play';
      /** Firestone 小写职业键，如 mage / deathknight */
      opponentClass?: string;
    };
  } | null;
}
