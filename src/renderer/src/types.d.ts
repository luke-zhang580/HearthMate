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

/** 我方当前手牌一张（对局中 turn>1）；来源提示字段缺省 = 本人牌库正常抽到 */
interface OwnHandCardVM {
  cardId: string;
  name: string;
  /** 当前费用（手牌 COST 标签优先） */
  cost: number;
  pos?: number;
  /** 卡库基础费用；仅在与当前费用不同时给出（减费/加费提示） */
  baseCost?: number;
  /** 非本人牌库正常抽到：发现 / 偷取 / 复制 / 生成 / 卡组码外 */
  gained?: boolean;
  /** 生成该牌的创建者（CREATOR / CREATOR_DBID） */
  creatorCardId?: string;
  creatorName?: string;
  /** 已在手中的回合数（NUM_TURNS_IN_HAND 或 当前回合 − 入手回合） */
  turnsInHand?: number;
  /** 锻造完成 */
  forged?: boolean;
}

interface DeckVM {
  name: string;
  source: 'auto' | 'manual' | 'none';
  code?: string;
  heroDbf?: number;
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
  hand?: OwnHandCardVM[];
  secrets?: { cardId: string; name: string; cost: number }[];
  /** DK 符文需求（血/霜/邪，总计≤3）；非 DK 卡组缺省 */
  runes?: { blood: number; frost: number; unholy: number };
  /**
   * 乱斗异形计数已观测（P3-26，超大手牌/牌库变体）：抽牌概率模型失真，
   * 渲染层应隐藏下一抽概率列（顶牌 % 与费用段概率）。本局粘性。
   */
  drawOddsUnreliable?: boolean;
  record?: { w: number; l: number; rate: number };
}

interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

interface PossibleCardVM {
  cardId: string;
  name: string;
  cost: number;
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
  turnsInHand?: number;
  forged?: boolean;
  stolen?: boolean;
  possibleCards?: PossibleCardVM[];
  gift?: boolean;
  markers?: string[];
  buffs?: { cardId: string; name: string }[];
  poolKey?: string;
}

interface OppSummonedVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  creatorCardId?: string;
  /** 创建者卡名（如「由 兽群呼唤 生成」） */
  creatorName?: string;
  possibleCards?: PossibleCardVM[];
  gift?: boolean;
  markers?: string[];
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
  archetype?: { name: string; matchedCount: number; confidence?: number; ambiguous?: boolean };
  guess?: { cardId: string; name: string; cost: number; seen: boolean }[];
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
  /** 开局先后手：coin=后手，play=先手；调度窗口未看全手牌时缺省，不猜 */
  coinPlay?: 'coin' | 'play';
  /**
   * 本局 pending 事件缓冲曾溢出丢最旧（P3-25，超长 catchup + 极晚 localPlayer）：
   * 回放后的对局视图可能不完整，渲染层应显示警示。
   */
  pendingOverflow?: boolean;
  unsupportedMode?: 'mercenaries';
  myHeroHp?: number;
  myHeroArmor?: number;
  oppHeroHp?: number;
  oppHeroArmor?: number;
  myMana?: number;
  oppMana?: number;
  myManaMax?: number;
  oppManaMax?: number;
  myHeroAtk?: number;
  oppHeroAtk?: number;
  mySpellPower?: number;
  oppSpellPower?: number;
  matchStartedAt?: number;
}

interface DiscoverCardVM {
  cardId: string;
  name: string;
  cost: number;
  inArenaPool?: boolean;
  wr?: number;
  wrN?: number;
}

interface DiscoverVM {
  sourceCardId?: string;
  sourceName?: string;
  cards: DiscoverCardVM[];
}

interface SessionRecapVM {
  wins: number;
  losses: number;
  tied: number;
  streak?: { result: 'WON' | 'LOST'; count: number };
  bgGames: number;
  bgAvgPlace?: number;
  bgPlaces?: number[];
  bgTop1?: number;
  bgTop4?: number;
  bgRatingDelta?: number;
}

/* ---- 计数器显隐模式（与 hs/specialCounters 同口径；typecheck 契约锁定） ---- */
type CounterVis = 'auto' | 'always' | 'never';
type CounterSide = 'mine' | 'opp';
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
  /** 战棋本地战斗模拟（简化估算） */
  showBgSim: boolean;
  showDiscover: boolean;
  showSession: boolean;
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
  extraWinBgBounds: { x: number; y: number; w: number; h: number };
  extraWinArenaBounds: { x: number; y: number; w: number; h: number };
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
  /** 联网拉取 Firestone 公开环境统计（默认开启） */
  cloudStatsEnabled: boolean;
  constructedRank: 'legend-diamond' | 'legend';
  constructedTime: 'last-patch' | 'past-seven' | 'past-three';
  bgMmrSlice: 'mmr-100';
  bgTimeSlice: 'last-patch' | 'past-seven' | 'past-three';
  /** 竞技场云统计时间窗（白名单；上游实测仅这两档，见 cloudSlices.ARENA_TIME_SLICES） */
  arenaTimeSlice: 'last-patch' | 'current-season' | 'past-3' | 'past-7' | 'past-20';
  /**
   * 实验性只读内存侧车（unityspy 风格）。
   * 只读进程内存、不注入、不修改游戏；默认开启。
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
  /** 磁盘 settings.json 版本；由主进程维护，界面不可写 */
  settingsVersion: number;
}

interface SecretCardVM {
  cardId: string;
  name: string;
  cost: number;
  possible: boolean;
  /** 会被哪些我方动作检验（hs/secrets SecretTrigger 字面量；空则省略） */
  triggers?: string[];
  /** 只能手动排除（不在触发表或条件日志不可知） */
  manualOnly?: boolean;
  /** 条件型：动作发生也未必触发，自动排除更保守 */
  conditional?: boolean;
  /** 用户手动排除（区别于自动排除，可点击恢复） */
  manual?: boolean;
}

interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
  /** 身份已知的对手奥秘（我方奥秘被偷等）；不参与候选池淘汰点击。 */
  known?: { cardId: string; name: string; cost: number }[];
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
  atk?: number;
  health?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  reborn?: boolean;
  windfury?: boolean;
  stealth?: boolean;
  frozen?: boolean;
  dormant?: boolean;
  lifesteal?: boolean;
  silenced?: boolean;
  immune?: boolean;
  cantAttack?: boolean;
  titanUsed?: number;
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
  myOverloadOwed: number;
  oppOverloadOwed: number;
  myOverloadLocked: number;
  oppOverloadLocked: number;
  mySpellsThisTurn: number;
  oppSpellsThisTurn: number;
  mySpellsLastTurn: number;
  oppSpellsLastTurn: number;
  myElementalsThisTurn: number;
  oppElementalsThisTurn: number;
  myElementalsLastTurn: number;
  oppElementalsLastTurn: number;
  myHeroPower: number;
  oppHeroPower: number;
  myTribes: string[];
  oppTribes: string[];
  myClassPlayed: number;
  oppClassPlayed: number;
  myCthunAtk: number;
  myCthunHp: number;
  oppCthunAtk: number;
  oppCthunHp: number;
  myJade: number;
  oppJade: number;
  myGalakrond: number;
  oppGalakrond: number;
  myCthunPieces: number;
  oppCthunPieces: number;
  myPogo: number;
  oppPogo: number;
  myWatchPost: number;
  oppWatchPost: number;
  myLibram: number;
  oppLibram: number;
  myRelic: number;
  oppRelic: number;
  /** 缺 TAG_SCRIPT_DATA_NUM_1 时缺省（整侧隐藏） */
  myAbyssalCurse?: number;
  oppAbyssalCurse?: number;
  myImbue: number;
  oppImbue: number;
  myStarship: number;
  oppStarship: number;
  mySecrets: number;
  oppSecrets: number;
  mySecretsSynergy?: boolean;
  oppSecretsSynergy?: boolean;
  myHoly: number;
  oppHoly: number;
  myHolySynergy?: boolean;
  oppHolySynergy?: boolean;
  myStarshipPieces: number;
  oppStarshipPieces: number;
  /* ---- 2026-09 扩充计数器（对标 Firestone；合成夹具验证，待真机复验）---- */
  /** 本局法术总数 */
  mySpellsPlayed: number;
  oppSpellsPlayed: number;
  mySpellsPlayedSynergy?: boolean;
  oppSpellsPlayedSynergy?: boolean;
  /** 本局连击牌 */
  myCombo: number;
  oppCombo: number;
  myComboSynergy?: boolean;
  oppComboSynergy?: boolean;
  /** 本局他职业牌 */
  myOtherClass: number;
  oppOtherClass: number;
  myOtherClassSynergy?: boolean;
  oppOtherClassSynergy?: boolean;
  /** 本局洗入牌库次数 */
  myShuffled: number;
  oppShuffled: number;
  myShuffledSynergy?: boolean;
  oppShuffledSynergy?: boolean;
  /** 本局英雄攻击次数 */
  myHeroAttacks: number;
  oppHeroAttacks: number;
  myHeroAttacksSynergy?: boolean;
  oppHeroAttacksSynergy?: boolean;
  /** 元素连续回合（含本回合） */
  myElementalStreak: number;
  oppElementalStreak: number;
  myElementalStreakSynergy?: boolean;
  oppElementalStreakSynergy?: boolean;
  /** 本局地标使用次数 */
  myLocationsUsed: number;
  oppLocationsUsed: number;
  myLocationsUsedSynergy?: boolean;
  oppLocationsUsedSynergy?: boolean;
  /** 己方回合内英雄受伤合计 */
  myDamageOnTurn: number;
  oppDamageOnTurn: number;
  myDamageOnTurnSynergy?: boolean;
  oppDamageOnTurnSynergy?: boolean;
  /** 本局龙进场数 */
  myDragonsSummoned: number;
  oppDragonsSummoned: number;
  myDragonsSummonedSynergy?: boolean;
  oppDragonsSummonedSynergy?: boolean;
  /** 本局海盗进场数 */
  myPiratesSummoned: number;
  oppPiratesSummoned: number;
  myPiratesSummonedSynergy?: boolean;
  oppPiratesSummonedSynergy?: boolean;
  /** 本局树人进场数 */
  myTreants: number;
  oppTreants: number;
  myTreantsSynergy?: boolean;
  oppTreantsSynergy?: boolean;
  /** 本局树人阵亡数 */
  myTreantsDead: number;
  oppTreantsDead: number;
  myTreantsDeadSynergy?: boolean;
  oppTreantsDeadSynergy?: boolean;
  /** 本局土灵魔像进场数 */
  myEarthenGolems: number;
  oppEarthenGolems: number;
  myEarthenGolemsSynergy?: boolean;
  oppEarthenGolemsSynergy?: boolean;
  /** 本局不稳定的骷髅阵亡数 */
  myVolatileSkeletons: number;
  oppVolatileSkeletons: number;
  myVolatileSkeletonsSynergy?: boolean;
  oppVolatileSkeletonsSynergy?: boolean;
  /** 本局艾尔文野猪阵亡数 */
  myElwynnBoars: number;
  oppElwynnBoars: number;
  myElwynnBoarsSynergy?: boolean;
  oppElwynnBoarsSynergy?: boolean;
  /** 本局混乱触须打出数 */
  myChaoticTendrils: number;
  oppChaoticTendrils: number;
  myChaoticTendrilsSynergy?: boolean;
  oppChaoticTendrilsSynergy?: boolean;
  /** 本局打出的非起始卡组牌 */
  myNotInDeck: number;
  oppNotInDeck: number;
  myNotInDeckSynergy?: boolean;
  oppNotInDeckSynergy?: boolean;
  /** 本局过载总量（OVERLOAD_THIS_GAME） */
  myOverloadGame: number;
  oppOverloadGame: number;
  myOverloadGameSynergy?: boolean;
  oppOverloadGameSynergy?: boolean;
  /** 本局法术花费法力 */
  mySpellMana: number;
  oppSpellMana: number;
  mySpellManaSynergy?: boolean;
  oppSpellManaSynergy?: boolean;
  /** 圣契减费合计 */
  myLibramReduction: number;
  oppLibramReduction: number;
  myLibramReductionSynergy?: boolean;
  oppLibramReductionSynergy?: boolean;
  /** 我方发现次数（对手侧日志不可见） */
  myDiscovers: number;
  myDiscoversSynergy?: boolean;
  /** 我方手牌中的龙（对手手牌身份多未知，不提供） */
  myDragonsInHand: number;
  myDragonsInHandSynergy?: boolean;
  /** 无界空宇：双方抽/用/毁事件总数（单例，两侧同值） */
  ceaseless: number;
  ceaselessSynergy?: boolean;
  myMinionsDiedThisTurn: number;
  oppMinionsDiedThisTurn: number;
  myCardsDrawnThisTurn: number;
  oppCardsDrawnThisTurn: number;
  myOverloadSynergy?: boolean;
  oppOverloadSynergy?: boolean;
  myElementalsSynergy?: boolean;
  oppElementalsSynergy?: boolean;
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
  myCthunSynergy?: boolean;
  oppCthunSynergy?: boolean;
  myJadeSynergy?: boolean;
  oppJadeSynergy?: boolean;
  myGalakrondSynergy?: boolean;
  oppGalakrondSynergy?: boolean;
  myCthunShatteredSynergy?: boolean;
  oppCthunShatteredSynergy?: boolean;
  myPogoSynergy?: boolean;
  oppPogoSynergy?: boolean;
  myWatchPostSynergy?: boolean;
  oppWatchPostSynergy?: boolean;
  myLibramSynergy?: boolean;
  oppLibramSynergy?: boolean;
  myRelicSynergy?: boolean;
  oppRelicSynergy?: boolean;
  myAbyssalSynergy?: boolean;
  oppAbyssalSynergy?: boolean;
  myImbueSynergy?: boolean;
  oppImbueSynergy?: boolean;
  myStarshipSynergy?: boolean;
  oppStarshipSynergy?: boolean;
}

/** 场上持续物：武器 / 任务进度 / 地标 */
interface EffectVM {
  cardId: string;
  name: string;
  cost: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
  durability?: number;
  damage?: number;
  atk?: number;
  cooldown?: number;
  uses?: number;
}

interface EffectsVM {
  mine: EffectVM[];
  opp: EffectVM[];
}

type GameChangerReason = 'quest' | 'location' | 'legendary' | 'titan' | 'objective';

interface GameChangerVM {
  cardId: string;
  name: string;
  cost: number;
  reason: GameChangerReason;
}

interface GameChangersVM {
  mine: GameChangerVM[];
  opp: GameChangerVM[];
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
  /**
   * 挂在该随从上的附魔 cardId（磁力 / 临时亡语等）。
   * 来自 enchParent→enchCards；上限 8，供 pro 引擎 enchantments 建模。
   */
  enchantCardIds?: string[];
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
  enchantCardIds?: string[];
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
  /**
   * 对手饰品在日志中不可见、无法证明其不存在：结果按「无对手饰品」模拟，
   * 存在乐观偏差（P3-31）。UI 应据此加提示标注。
   */
  trinketsUnknown?: boolean;
  bestMine?: { cardId: string; atk: number; health: number }[];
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
  /** 战网名（日志 PlayerName）；未解析时缺省 */
  playerName?: string;
  /** 与该英雄的交手阵容历史（最近若干次） */
  boards?: BgBoardSnapVM[];
  /** 该英雄已获得的饰品（若日志可见） */
  trinkets?: { cardId: string; name: string }[];
  heroPowerCardId?: string;
  questRewards?: string[];
  /** 酒馆升级时机（等级升高时的回合） */
  tierUps?: { tier: number; turn: number }[];
  /** Firestone 公开统计：场均名次（可选） */
  avgPlace?: number;
  /** Firestone 公开统计：前四率百分比 0–100（可选） */
  top4Pct?: number;
  /** Firestone 公开统计：冠军率百分比 0–100（可选；缺 placementDistribution 时不设） */
  top1Pct?: number;
  /** Firestone 公开统计样本量 */
  cloudN?: number;
}

/** 酒馆战棋面板；非战棋对局为 null */
interface BgVM {
  heroes: BgHeroVM[];
  /** 上次战斗开始时我方场上随从快照 */
  myCombatBoard?: BgBoardSnapVM;
  duoBoards?: { myTeammate?: BgDuoBoardVM; oppTeammate?: BgDuoBoardVM };
  /** 本地战斗模拟胜率（百分比 0–100）；不足或关闭时为 null */
  simResult?: BgSimResultVM | null;
  /**
   * 当前模拟器不能可靠覆盖的模式；存在时禁止自动模拟与手动重摆。
   * 'anomaly' = 本局异常不在官方引擎白名单内（P0-2 fail-close）。
   */
  simUnsupportedReason?: 'duo' | 'trinket' | 'dark-gift' | 'anomaly';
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
  /** 本局可用部落（日志 BACON_SUBSET_* / 内存）；有则覆盖 seenRaces */
  availableRaces?: string[];
  /** 差一张三连（场+手，不含商店） */
  triplesNear?: { cardId: string; name: string }[];
  gold?: number;
  goldNext?: number;
  bloodGemAtk?: number;
  bloodGemHealth?: number;
  hpCurve?: { turn: number; mine: number; opp?: number }[];
  shop?: { cardId: string; name: string; cost: number }[];
  oppMmr?: { name: string; rating: number; rank?: number }[];
}

/** 战棋随从池浏览器；非战棋对局为 null */
interface BgPoolVM {
  tiers: {
    tier: number;
    minions: { cardId: string; name: string; races: string[]; seen?: number; remaining?: number }[];
  }[];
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
  affectKind?: 'costReduce' | 'buff';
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
  /** 当前品质官网插画（金色/钻石/异画；有则优先于 HSJSON 普图） */
  premiumImage?: string;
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

interface MatchBgCombatMinion {
  cardId: string;
  name?: string;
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

interface MatchBgCombat {
  mine: MatchBgCombatMinion[];
  opp: MatchBgCombatMinion[];
  myHero?: string;
  oppHero?: string;
  myTier?: number;
  oppTier?: number;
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
  bgRating?: number;
  bgLastCombat?: MatchBgCombat;
  rank?: { league?: number; stars?: number; legend?: number };
  coinPlay?: 'coin' | 'play';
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
  byCoin: Record<string, MatchSummaryBucket>;
  byDuration: Record<string, MatchSummaryBucket>;
  byDeckList: Record<string, MatchSummaryBucket>;
  deckListKeys: Record<string, string>;
  facets: {
    gameTypes: string[];
    myClasses: string[];
    formatTypes: string[];
    months: string[];
    oppClasses: string[];
  };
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
  pickRateHighWins?: number;
  pickRateImpact?: number;
  offeredN?: number;
  wrLowerBound?: number;
  playedWr?: number;
  playedN?: number;
  deckImpact?: number;
  drawnImpact?: number;
  projectedDeckScore?: number;
  deckAdj?: number;
  rankScore?: number;
  recommended?: boolean;
  synergies?: string[];
  lowData?: boolean;
  isPackageCard?: boolean;
  packageOf?: string;
}

interface ArenaOfferVM {
  cards: ArenaOfferCardVM[];
  source: 'memory';
  statsMode?: 'normal' | 'underground';
  statsContext?:
    | 'global'
    | 'deathknight'
    | 'demonhunter'
    | 'druid'
    | 'hunter'
    | 'mage'
    | 'paladin'
    | 'priest'
    | 'rogue'
    | 'shaman'
    | 'warlock'
    | 'warrior';
  classWr?: number;
}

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
    /** 最近一次更新检查失败原因；成功后清掉 */
    updateCheckError?: string;
    hotkeyRegisterError?: string;
    autoLaunchError?: string;
    /** 更新源是否已配置（未配置时更新检查不可用） */
    updateSourceConfigured: boolean;
    /** OBS WebSocket 是否已连接 */
    obsConnected?: boolean;
    /**
     * OBS 端存在非本端启动的录像（P3-28）：本应用想录但按所有权对账不认领、不打断，
     * 用户可能误以为在录——true 时 UI 应提示。未启用 OBS 时缺省。
     */
    obsForeignRecording?: boolean;
    /** OBS 认证失败（缺密码/错密码）；设置变更后清掉 */
    obsAuthError?: string;
    extraDeckWindowReady?: boolean;
    /** Twitch IRC 机器人是否已连接 */
    twitchConnected?: boolean;
    /** OBS 浏览器源 HTTP 服务是否就绪；地址经 getHttpOverlayUrl 拉取 */
    httpOverlayReady?: boolean;
    /** Firestone 数据源自报更新时间（epoch ms）；未提供时缺省 */
    cloudStatsUpdatedAt?: number;
    /** 本地最近一次成功抓取时间；有此值即表示拉取已完成 */
    cloudStatsFetchedAt?: number;
    /** 实验性只读内存侧车状态；未启用时缺省 */
    memReader?: {
      attached: boolean;
      scene?: number;
      rank?: string;
      bgRating?: number;
      arenaChoices?: string[];
      arenaPackages?: string[][];
      arenaPackagePopup?: string[];
      error?: string;
      offsetsSuspect?: boolean;
      hoverCardId?: string;
      bgShop?: string[];
      bgRaces?: string[];
      rankDetail?: {
        standard?: { league?: number; stars?: number; legend?: number };
        wild?: { league?: number; stars?: number; legend?: number };
      };
    };
    arenaSeason?: {
      games: number;
      wins: number;
      losses: number;
      avgWins?: number;
      avgScore?: number;
      highWins: number;
      startTs: number;
    };
    arenaOffer?: ArenaOfferVM;
    /** Arena.log SetDraftMode；未读到时缺省 */
    arenaDraftMode?: string;
  };
  cardsDb: {
    status: 'idle' | 'downloading' | 'ready' | 'error';
    locale: string;
    count: number;
    error?: string;
    relatedError?: { message: string; page?: number; attempts?: number };
    firestone?: { version: string; related: number };
  };
  deck: DeckVM | null;
  opp: OppVM;
  game: GameVM;
  secrets: SecretVM | null;
  grave: GraveVM | null;
  board: BoardVM | null;
  counters: CountersVM | null;
  effects: EffectsVM | null;
  gameChangers: GameChangersVM | null;
  discover: DiscoverVM | null;
  session: SessionRecapVM | null;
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
    /** 任一云端点降级（网络/结构校验失败）：UI 挂「数据源异常」徽标（P2-20c）。
     *  即使全部端点无数据，云开启且降级时本对象也会以 { degraded: true } 形态存在 */
    degraded?: boolean;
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
    arenaClasses?: {
      underground?: { playerClass: string; games: number; wins: number; wr: number }[];
      normal?: { playerClass: string; games: number; wins: number; wr: number }[];
    };
  } | null;
}

/**
 * 主窗口 preload（preload.ts）的真实暴露面。
 * toggleSecret / simulateBgBattle 仅悬浮层暴露，主窗不可调（见 OverlayApi）。
 */
interface MainApi {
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
