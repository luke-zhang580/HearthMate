/**
 * 对局会话工厂：resetAfterGame / resetBg 必须整体换成新实例，
 * 新增可重置字段时加进对应 factory，由类型约束漏赋。
 * Tracker 持有 cs / bg 两块，不再把字段摊在类上。
 */
import type { PowerEvent } from './hs/powerLog';
import type {
  BgBoardCardVM,
  BgSimResultVM,
  BgSimUnknownInput,
  GameVM,
  MatchTimelinePlay,
} from './types';
import type {
  BgBoardSnap,
  BgHeroEntry,
  BgMinionCombat,
  DeckEntry,
  EffectEntry,
  GraveEntry,
} from './trackerModel';

export interface OppHandRec {
  entityId: number;
  turn: number;
  origin: 'start' | 'drawn' | 'created';
  cardId?: string;
  creatorCardId?: string;
}

export interface DiscoverSession {
  choiceId: number;
  playerId?: number;
  sourceCardId?: string;
  cards: { entityId: number; cardId: string }[];
}

/** 牌库内已知牌的来源（L3/L4）；顺序即可信度从高到低无关，仅用于 UI 标注 */
export type DeckKnownSource = 'reveal' | 'joust' | 'copied' | 'shuffledByMe' | 'dredge';

/**
 * 牌库里身份已知的一张牌（L3/L4）。position 为日志 ZONE_POSITION（1 = 牌库顶）；
 * 只有效果本身宣告了位置（挖掘置底 / 置于牌库顶）时才落 'top' / 'bottom'。
 */
export interface DeckKnownEntry {
  cardId: string;
  position?: 'top' | 'bottom' | number;
  source: DeckKnownSource;
}

/** 场上随从的布尔战斗关键词 */
export type BoardFlag =
  | 'taunt'
  | 'divineShield'
  | 'poisonous'
  | 'reborn'
  | 'windfury'
  | 'stealth'
  | 'frozen'
  | 'dormant'
  | 'lifesteal'
  | 'silenced'
  | 'immune'
  | 'cantAttack';

/** 单个场上随从的战斗状态；字段缺省表示日志尚未给出该维度 */
export interface BoardEntityState {
  /** ATK 标签的控制者（怒风等按边计数要它） */
  controller?: number;
  atk?: number;
  health?: number;
  damage?: number;
  flags: Set<BoardFlag>;
}

/** 日志标签 → 布尔关键词（同义标签映到同一关键词） */
export const BOARD_TAG_FLAGS: Readonly<Record<string, BoardFlag>> = {
  TAUNT: 'taunt',
  DIVINE_SHIELD: 'divineShield',
  POISONOUS: 'poisonous',
  VENOMOUS: 'poisonous',
  REBORN: 'reborn',
  WINDFURY: 'windfury',
  MEGA_WINDFURY: 'windfury',
  STEALTH: 'stealth',
  FROZEN: 'frozen',
  DORMANT: 'dormant',
  LIFESTEAL: 'lifesteal',
  SILENCED: 'silenced',
  IMMUNE: 'immune',
  CANT_ATTACK: 'cantAttack',
};

/** 取（必要时新建）某实体的场面状态 */
export function boardEntityState(
  board: Map<number, BoardEntityState>,
  entityId: number,
): BoardEntityState {
  let state = board.get(entityId);
  if (!state) {
    state = { flags: new Set() };
    board.set(entityId, state);
  }
  return state;
}

export interface ConstructedSession {
  myPlayerId: number;
  pending: PowerEvent[];
  pendingHead: number;
  created: Map<string, number>;
  myPlayed: Map<string, number>;
  oppPlayed: Map<string, number>;
  playTimeline: MatchTimelinePlay[];
  /**
   * playTimeline 已丢过最早的记录（L9）。环形缓冲保住最近 MAX_PLAY_TIMELINE 条，
   * 但 firstPlayed 一类"最早打出"的生成池条件从此不可全信，必须能被看见。
   */
  playTimelineTruncated: boolean;
  oppPremium: Map<string, number>;
  oppSummoned: Map<string, { count: number; creatorCardId?: string }>;
  entityPos: Map<number, number>;
  oppEntries: Map<number, DeckEntry>;
  /** cardId → 对手导入卡组 dbf（null = 负缓存）；随会话重置，oppEntries 变更时须清空（T-08） */
  oppDbfByCardId: Map<string, number | null>;
  oppDeckImported: boolean;
  oppDeckModelTainted: boolean;
  oppHand: Map<number, OppHandRec>;
  mulliganCount: number;
  openingCoinPlay: 'coin' | 'play' | undefined;
  myHandGained: Map<number, { cardId: string; foreign: boolean }>;
  myHand: Map<number, string>;
  heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
  reconnectHeldReplay: Set<number>;
  /** 合成重连时对手手牌来源快照；入手重放命中则原样恢复，防止 CREATED→HAND 误判 created。 */
  reconnectOppHandReplay: Map<number, OppHandRec>;
  /**
   * 合成重连时我方手牌「获得」快照（T-01）：快照期 to:'HAND' 视为身份未知，
   * 命中则原样恢复，未命中不标 gained；重放结束（首个真实块）后不再消费。
   */
  reconnectMyHandGainedReplay: Map<number, { cardId: string; foreign: boolean }>;
  /** 本局 localPlayer 由 tracker 弱启发（仅我方手牌带身份）解析，而非解析器玩家名（L-23） */
  localHeuristic: boolean;
  /** 弱启发结论与解析器随后给出的 localPlayer 不一致（L-23）：本局视图不可信，只告警 */
  localHeuristicConflict: boolean;
  /** 最近几次发现会话（choiceId → 会话），供迟到的 EntitiesChosen 归因（T-14） */
  recentDiscovers: Map<number, DiscoverSession>;
  fizzleSnapshot: string[] | null;
  lastBattlecryCardId: string | null;
  pendingDeckExit: Map<number, { mine: boolean }>;
  myDeckOrigin: Map<number, string>;
  oppDeckOrigin: Map<number, string>;
  myDeckDebited: Set<number>;
  oppDeckDebited: Set<number>;
  myDeckGenerated: Set<number>;
  oppDeckGenerated: Set<number>;
  /**
   * 牌库中身份已知的牌（L3/L4），按实体 id 索引。对手侧来自揭示 / 斗蛐蛐 / 复制 /
   * 我方洗入；我方侧用于牌库顶 / 底已知牌（挖掘、「置于牌库顶」效果）。
   * 实体离库即删除——模型只描述"现在还在库里"的牌。
   */
  myDeckKnown: Map<number, DeckKnownEntry>;
  oppDeckKnown: Map<number, DeckKnownEntry>;
  heroes: Map<number, string>;
  counts: { myHand: number; myDeck: number; oppHand: number; oppDeck: number };
  game: GameVM;
  meta: { buildNumber?: number; gameType?: string; formatType?: string; scenarioId?: number };
  myName: string | undefined;
  oppName: string | undefined;
  matchSourceKey: string | undefined;
  activeSecrets: Map<number, Set<string>>;
  secretCreators: Map<number, string>;
  /** 我方奥秘被偷后身份仍已知：entityId → cardId，与 activeSecrets 同步删除。 */
  oppKnownSecrets: Map<number, string>;
  secretManualExcluded: Set<string>;
  pendingSecretElims: { ids: string[]; targets: number[]; requireInPlayEntityId?: number }[];
  myCardsPlayedThisTurn: number;
  oppCardsPlayedThisTurn: number;
  myCardsDrawnThisTurn: number;
  oppCardsDrawnThisTurn: number;
  mySpellsThisTurn: number;
  oppSpellsThisTurn: number;
  mySpellsLastTurn: number;
  oppSpellsLastTurn: number;
  myElementalsThisTurn: number;
  oppElementalsThisTurn: number;
  myElementalsLastTurn: number;
  oppElementalsLastTurn: number;
  overloadOwed: Map<number, number>;
  overloadLocked: Map<number, number>;
  discover: DiscoverSession | null;
  forgedEntities: Set<number>;
  turnsInHand: Map<number, number>;
  stolenHand: Set<number>;
  enchParent: Map<number, number>;
  enchCards: Map<number, string>;
  oppHandBuffs: Map<number, Map<number, string>>;
  playerNames: Map<number, string>;
  myHandEnterTurn: Map<number, { turn: number; fromMulligan: boolean }>;
  myDragonsPlayed: number;
  oppDragonsPlayed: number;
  myClassPlayed: number;
  oppClassPlayed: number;
  /** 本局英雄攻击次数（ATTACK 块攻击者为英雄；Shockspitter） */
  myHeroAttacks: number;
  oppHeroAttacks: number;
  /** 本局在己方回合内英雄受到的伤害合计（DAMAGE 增量口径；Party Planner Vona） */
  myDamageOnTurn: number;
  oppDamageOnTurn: number;
  /** 本局洗入牌库的牌数（非 DECK 区 → DECK，排除开局发牌） */
  myShuffled: number;
  oppShuffled: number;
  /** 本局地标使用次数（LOCATION_ACTION_COOLDOWN 0→>0 转换） */
  myLocationsUsed: number;
  oppLocationsUsed: number;
  /** 本局我方发现次数（EntityChoices 来源卡带 DISCOVER；对手侧日志不可见） */
  myDiscovers: number;
  /** 已完成回合中连续打出元素的回合数（当前回合另由 *ElementalsThisTurn 判定） */
  myElementalStreak: number;
  oppElementalStreak: number;
  /** 本局进场随从按种族/衍生物计数（含召唤，非仅打出） */
  myDragonsSummoned: number;
  oppDragonsSummoned: number;
  myPiratesSummoned: number;
  oppPiratesSummoned: number;
  myTreants: number;
  oppTreants: number;
  myEarthenGolems: number;
  oppEarthenGolems: number;
  /** 本局打出法术实际花费法力合计（手牌 COST 标签优先，缺省卡库费用；纳迦巨人） */
  mySpellMana: number;
  oppSpellMana: number;
  /** 本局打出的非起始卡组牌（我方：离手时 myHandGained 命中；对手：手牌来源 created/带创建者） */
  myNotInDeckPlayed: number;
  oppNotInDeckPlayed: number;
  /** 玩家标签 OVERLOAD_THIS_GAME */
  overloadThisGame: Map<number, number>;
  /** 我方手牌实体的创建者卡牌 id（CREATOR / CREATOR_DBID；离手即删） */
  myHandCreator: Map<number, string>;
  corpses: Map<number, number>;
  corpsesSpent: Map<number, number>;
  excavateTier: Map<number, number>;
  maxResources: Map<number, number>;
  heroPowerUsed: Map<number, number>;
  jadeGolem: Map<number, number>;
  invokeCount: Map<number, number>;
  cthunAtkBuff: Map<number, number>;
  cthunHpBuff: Map<number, number>;
  cthunEye: Map<number, number>;
  cthunBody: Map<number, number>;
  cthunMaw: Map<number, number>;
  cthunHeart: Map<number, number>;
  scriptDataNum1: Map<number, number>;
  /** 附魔的第二个 scriptData（血宝石生命加成等）；与 scriptDataNum1 成对喂给引擎 */
  scriptDataNum2: Map<number, number>;
  imbue: Map<number, number>;
  starshipDiscount: Map<number, number>;
  titanUsed1: Map<number, number>;
  titanUsed2: Map<number, number>;
  titanUsed3: Map<number, number>;
  heroVitals: Map<number, { health?: number; damage: number; armor: number }>;
  /** 当前写入 heroVitals 的英雄实体；换英雄时整份重置，避免新旧血甲拼在一起 */
  heroEntityId: Map<number, number>;
  extraTurnCandidate: boolean;
  currentPlayerAtTurn: number;
  minionsInPlay: Map<number, { controller: number; cardId: string; seq: number }>;
  unknownTypeInPlay: Map<number, number>;
  /**
   * 场上随从的战斗状态，按实体聚合（审阅 §1.3-3）。
   * 此前是 14 个并列 Set/Map（playAtk / playHp / playTaunt / …），
   * 离场清理要手写 14 个 delete、标签落账要 13 层三目链。
   */
  board: Map<number, BoardEntityState>;
  mana: Map<number, number>;
  manaUsed: Map<number, number>;
  heroAtk: Map<number, number>;
  spellPower: Map<number, number>;
  weaponAtk: Map<number, number>;
  entityCost: Map<number, number>;
  mySecretCards: Map<number, string>;
  playSeq: number;
  pendingDropWarned: boolean;
  pendingOverflowed: boolean;
  myGrave: Map<string, GraveEntry>;
  oppGrave: Map<string, GraveEntry>;
  deathSeq: number;
  fatigue: Map<number, number>;
  myMinionsDied: number;
  oppMinionsDied: number;
  myMinionsDiedThisTurn: number;
  oppMinionsDiedThisTurn: number;
  mySpellSchools: Map<string, number>;
  oppSpellSchools: Map<string, number>;
  myCardsDrawn: number;
  oppCardsDrawn: number;
  myThinkMs: number;
  oppThinkMs: number;
  turnStartWall: number;
  effects: Map<number, EffectEntry>;
  questTagCache: Map<number, { progress?: number; total?: number }>;
}

export interface BgSession {
  bgMode: boolean;
  heroesBg: Map<number, BgHeroEntry>;
  bgPlayerHero: Map<number, number>;
  bgMyHeroEid: number;
  bgNextOppPid: number;
  bgTeamByPid: Map<number, number>;
  bgBoardBuf: Map<number, BgBoardCardVM>;
  bgDuoBoardBuf: Map<number, Map<number, BgBoardCardVM>>;
  bgDuoObservedPids: Set<number>;
  bgDuoCombatBoards: Map<number, BgBoardSnap>;
  bgBoardCollecting: boolean;
  bgBoardFrozen: boolean;
  bgTriplesFrozen: boolean;
  bgPlayPos: Map<number, number>;
  bgBoardSnapTurn: number;
  bgBoardOwnerPid: number;
  bgLastCombatOppPid: number;
  bgLastBoardGlobal: BgBoardCardVM[];
  bgLastBoardGlobalKnown: boolean;
  bgBoardsGlobal: BgBoardSnap[];
  bgMyPlayMinions: Map<number, { cardId: string; name: string; cost: number }>;
  bgTriplesNear: { cardId: string; name: string }[];
  bgPremiumEntities: Set<number>;
  bgHandTypes: Map<number, string>;
  bgMinionCombat: Map<number, BgMinionCombat>;
  myCombatBoard: BgBoardSnap | null;
  bgSimResult: BgSimResultVM | null;
  bgDuoDataReady: boolean;
  /**
   * 本局概率隐藏的原因（fail-close 标签）。'mega-windfury'（B-22）：solo + 白名单异常
   * + 超级风怒，basic 引擎不懂异常、pro 引擎无该字段，两边都不能出结果。
   */
  bgSimUnsupportedReason: 'trinket' | 'dark-gift' | 'anomaly' | 'mega-windfury' | undefined;
  /** B4：本次模拟吃到引擎默认值的未知输入；与 bgSimResult 同批产生 */
  bgSimUnknownInputs: BgSimUnknownInput[];
  /** 本局真出现过噩梦礼品实体/附魔（B2：判定只看实体存在性，不再按 build 号开窗） */
  bgDarkGiftSeen: boolean;
  bgSimTiers: { mine: number; opp: number } | null;
  bgAnomalyCardId: string | null;
  bgMyTrinkets: Map<number, string>;
  bgPendingTrinkets: Map<number, Map<number, string>>;
  bgSeenRaces: Set<string>;
  bgAvailableRaces: Set<string>;
  /**
   * 随从池占用（T-23 / B1）：基础随从 id → **我方当前占着**的份数（金卡算 3）。
   * 口径见 BgOps.noteBgPoolHolding：只记我方 PLAY/HAND 的持有，离场即回补。
   * 只有战棋局写，故挂 BgSession；构筑会话不再背这几个集合。
   */
  bgPoolSeen: Map<string, number>;
  /** 当前被记为占用的实体 id（= bgPoolHeld 的键集，供快速判活） */
  bgPoolCounted: Set<number>;
  /** 实体 id → 它占用的池份（base + 份数）；释放时按这里回补，不再反查卡库 */
  bgPoolHeld: Map<number, { base: string; copies: number }>;
  bgGold: Map<number, number>;
  bgGoldNext: Map<number, number>;
  bgBloodGemAtk: Map<number, number>;
  bgBloodGemHealth: Map<number, number>;
  bgHpCurve: { turn: number; mine: number; opp?: number }[];
  bgShop: Map<number, { cardId: string; name: string; cost: number }>;
  /** pid → 当前英雄技能（HERO_POWER 实体进 PLAY 即记，换英雄自然覆盖；D5 模拟输入）。
   * exhausted 镜像该实体的 EXHAUSTED tag=「本回合已用」；tag 从未到达时缺省 → used=false（安全向） */
  bgHeroPowerByPid: Map<number, { cardId: string; entityId: number; exhausted?: boolean }>;
  /** 任务奖励实体（BATTLEGROUND_QUEST_REWARD 进 PLAY）；按 eid 键便于离场清理（D5） */
  bgQuestRewardEids: Map<number, { pid: number; cardId: string }>;
  /**
   * 英雄选择阶段的候选英雄（entityId → cardId）。
   * 选人时候选以 CARDTYPE=HERO 进我方 HAND；选定后候选离开 HAND（选中的进 PLAY，
   * 其余移出对局），届时清空。只在对局早期收集，避免把局中换皮肤之类当候选。
   */
  bgHeroPicks: Map<number, string>;
  /**
   * B5：我方出牌流水推导的引擎全局计数（BgsPlayerGlobalInfo 子集）。
   * 只记我方——对手的招募阶段日志不可见，对手侧一律留 0 并在 VM 里标注为未知。
   * turn 字段是「本回合」类计数的归属回合，回合推进时惰性清零。
   */
  bgGlobalCounts: {
    goldenPlayed: number;
    piratesPlayed: number;
    beastsPlayed: number;
    tavernSpellsGame: number;
    turn: number;
    cardsPlayedTurn: number;
    elementalsPlayedTurn: number;
    tavernSpellsTurn: number;
  };
}

export function emptyConstructedSession(): ConstructedSession {
  return {
    myPlayerId: 0,
    pending: [],
    pendingHead: 0,
    created: new Map(),
    myPlayed: new Map(),
    oppPlayed: new Map(),
    playTimeline: [],
    playTimelineTruncated: false,
    oppPremium: new Map(),
    oppSummoned: new Map(),
    entityPos: new Map(),
    oppEntries: new Map(),
    oppDbfByCardId: new Map(),
    oppDeckImported: false,
    oppDeckModelTainted: false,
    oppHand: new Map(),
    mulliganCount: 0,
    openingCoinPlay: undefined,
    myHandGained: new Map(),
    myHand: new Map(),
    heldSpellCasts: new Map(),
    reconnectHeldReplay: new Set(),
    reconnectOppHandReplay: new Map(),
    reconnectMyHandGainedReplay: new Map(),
    localHeuristic: false,
    localHeuristicConflict: false,
    recentDiscovers: new Map(),
    fizzleSnapshot: null,
    lastBattlecryCardId: null,
    pendingDeckExit: new Map(),
    myDeckOrigin: new Map(),
    oppDeckOrigin: new Map(),
    myDeckDebited: new Set(),
    oppDeckDebited: new Set(),
    myDeckGenerated: new Set(),
    oppDeckGenerated: new Set(),
    myDeckKnown: new Map(),
    oppDeckKnown: new Map(),
    heroes: new Map(),
    counts: { myHand: 0, myDeck: 0, oppHand: 0, oppDeck: 0 },
    game: { inGame: false, turn: 0, myTurn: false, myThinkSec: 0, oppThinkSec: 0 },
    meta: {},
    myName: undefined,
    oppName: undefined,
    matchSourceKey: undefined,
    activeSecrets: new Map(),
    secretCreators: new Map(),
    oppKnownSecrets: new Map(),
    secretManualExcluded: new Set(),
    pendingSecretElims: [],
    myCardsPlayedThisTurn: 0,
    oppCardsPlayedThisTurn: 0,
    myCardsDrawnThisTurn: 0,
    oppCardsDrawnThisTurn: 0,
    mySpellsThisTurn: 0,
    oppSpellsThisTurn: 0,
    mySpellsLastTurn: 0,
    oppSpellsLastTurn: 0,
    myElementalsThisTurn: 0,
    oppElementalsThisTurn: 0,
    myElementalsLastTurn: 0,
    oppElementalsLastTurn: 0,
    overloadOwed: new Map(),
    overloadLocked: new Map(),
    discover: null,
    forgedEntities: new Set(),
    turnsInHand: new Map(),
    stolenHand: new Set(),
    enchParent: new Map(),
    enchCards: new Map(),
    oppHandBuffs: new Map(),
    playerNames: new Map(),
    myHandEnterTurn: new Map(),
    myDragonsPlayed: 0,
    oppDragonsPlayed: 0,
    myClassPlayed: 0,
    oppClassPlayed: 0,
    myHeroAttacks: 0,
    oppHeroAttacks: 0,
    myDamageOnTurn: 0,
    oppDamageOnTurn: 0,
    myShuffled: 0,
    oppShuffled: 0,
    myLocationsUsed: 0,
    oppLocationsUsed: 0,
    myDiscovers: 0,
    myElementalStreak: 0,
    oppElementalStreak: 0,
    myDragonsSummoned: 0,
    oppDragonsSummoned: 0,
    myPiratesSummoned: 0,
    oppPiratesSummoned: 0,
    myTreants: 0,
    oppTreants: 0,
    myEarthenGolems: 0,
    oppEarthenGolems: 0,
    mySpellMana: 0,
    oppSpellMana: 0,
    myNotInDeckPlayed: 0,
    oppNotInDeckPlayed: 0,
    overloadThisGame: new Map(),
    myHandCreator: new Map(),
    corpses: new Map(),
    corpsesSpent: new Map(),
    excavateTier: new Map(),
    maxResources: new Map(),
    heroPowerUsed: new Map(),
    jadeGolem: new Map(),
    invokeCount: new Map(),
    cthunAtkBuff: new Map(),
    cthunHpBuff: new Map(),
    cthunEye: new Map(),
    cthunBody: new Map(),
    cthunMaw: new Map(),
    cthunHeart: new Map(),
    scriptDataNum1: new Map(),
    scriptDataNum2: new Map(),
    imbue: new Map(),
    starshipDiscount: new Map(),
    titanUsed1: new Map(),
    titanUsed2: new Map(),
    titanUsed3: new Map(),
    heroVitals: new Map(),
    heroEntityId: new Map(),
    extraTurnCandidate: false,
    currentPlayerAtTurn: 0,
    minionsInPlay: new Map(),
    unknownTypeInPlay: new Map(),
    board: new Map(),
    mana: new Map(),
    manaUsed: new Map(),
    heroAtk: new Map(),
    spellPower: new Map(),
    weaponAtk: new Map(),
    entityCost: new Map(),
    mySecretCards: new Map(),
    playSeq: 0,
    pendingDropWarned: false,
    pendingOverflowed: false,
    myGrave: new Map(),
    oppGrave: new Map(),
    deathSeq: 0,
    fatigue: new Map(),
    myMinionsDied: 0,
    oppMinionsDied: 0,
    myMinionsDiedThisTurn: 0,
    oppMinionsDiedThisTurn: 0,
    mySpellSchools: new Map(),
    oppSpellSchools: new Map(),
    myCardsDrawn: 0,
    oppCardsDrawn: 0,
    myThinkMs: 0,
    oppThinkMs: 0,
    turnStartWall: 0,
    effects: new Map(),
    questTagCache: new Map(),
  };
}

export function emptyBgSession(): BgSession {
  return {
    bgMode: false,
    heroesBg: new Map(),
    bgPlayerHero: new Map(),
    bgMyHeroEid: 0,
    bgNextOppPid: 0,
    bgTeamByPid: new Map(),
    bgBoardBuf: new Map(),
    bgDuoBoardBuf: new Map(),
    bgDuoObservedPids: new Set(),
    bgDuoCombatBoards: new Map(),
    bgBoardCollecting: false,
    bgBoardFrozen: false,
    bgTriplesFrozen: false,
    bgPlayPos: new Map(),
    bgBoardSnapTurn: 0,
    bgBoardOwnerPid: 0,
    bgLastCombatOppPid: 0,
    bgLastBoardGlobal: [],
    bgLastBoardGlobalKnown: false,
    bgBoardsGlobal: [],
    bgMyPlayMinions: new Map(),
    bgTriplesNear: [],
    bgPremiumEntities: new Set(),
    bgHandTypes: new Map(),
    bgMinionCombat: new Map(),
    myCombatBoard: null,
    bgSimResult: null,
    bgDuoDataReady: false,
    bgSimUnsupportedReason: undefined,
    bgSimUnknownInputs: [],
    bgDarkGiftSeen: false,
    bgSimTiers: null,
    bgAnomalyCardId: null,
    bgMyTrinkets: new Map(),
    bgPendingTrinkets: new Map(),
    bgSeenRaces: new Set(),
    bgAvailableRaces: new Set(),
    bgPoolSeen: new Map(),
    bgPoolCounted: new Set(),
    bgPoolHeld: new Map(),
    bgGold: new Map(),
    bgGoldNext: new Map(),
    bgBloodGemAtk: new Map(),
    bgBloodGemHealth: new Map(),
    bgHpCurve: [],
    bgShop: new Map(),
    bgHeroPowerByPid: new Map(),
    bgQuestRewardEids: new Map(),
    bgHeroPicks: new Map(),
    bgGlobalCounts: {
      goldenPlayed: 0,
      piratesPlayed: 0,
      beastsPlayed: 0,
      tavernSpellsGame: 0,
      turn: 0,
      cardsPlayedTurn: 0,
      elementalsPlayedTurn: 0,
      tavernSpellsTurn: 0,
    },
  };
}

export function applySessionReset<T extends object>(target: T, next: object): void {
  Object.assign(target, next);
}
