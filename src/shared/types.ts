import type { CounterModes } from './counters.js';
import type { ArenaStatContext } from './arena.js';
import type { TrackedMechanic } from './cardMarkers.js';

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

/**
 * 我方当前手牌一张（`DeckVM.hand` 的元素）。
 * 悬浮层「手牌」区与手牌 → 记牌器高亮的行都用它；对局中且手牌非空时逐帧产出。
 */
export interface OwnHandCardVM {
  cardId: string;
  name: string;
  /** 当前费用（手牌 COST 标签优先） */
  cost: number;
  pos?: number;
  /** 入手回合（TURN 标签；调度期入手为 0） */
  turn?: number;
  /** 卡库基础费用；仅在与当前费用不同时给出（减费/加费提示） */
  baseCost?: number;
  /** 非本人牌库正常抽到：发现 / 偷取 / 复制 / 生成 / 卡组码外 */
  gained?: boolean;
  /** 生成该牌的创建者（CREATOR / CREATOR_DBID） */
  creatorCardId?: string;
  creatorName?: string;
  /** 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合） */
  turnsInHand?: number;
  /** 锻造完成 */
  forged?: boolean;
  /** 从对手手上偷来 */
  stolen?: boolean;
}

export interface DeckVM {
  name: string;
  source: 'auto' | 'manual' | 'none';
  code?: string;
  /** 卡组英雄 dbfId（组卡编码用） */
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
  mulliganHand?: CardLiteVM[];
  /**
   * 我方当前手牌（inGame 且手牌非空时给出；按 pos → cost → 卡名排序）。
   * 悬浮层「手牌」区与高亮目标用它
   */
  hand?: OwnHandCardVM[];
  /**
   * 死亡骑士符文槽：卡组内各卡 runeCost 的分量最大值（备牌区一并计入；
   * 合法卡组三系总和 ≤3）。非 DK / 无符文卡时缺省。
   */
  runes?: { blood: number; frost: number; unholy: number };
  /**
   * 乱斗异形计数已观测（P3-26，超大手牌/牌库变体）：抽牌概率模型失真，
   * 渲染层应隐藏下一抽概率列（顶牌 % 与费用段概率）。本局粘性。
   */
  /** 本机同牌表战绩（含卡组码不同的版本）；无对局缺省 */
  record?: { w: number; l: number; rate: number };
  /** 我方牌库顶已知牌（挖掘 / 「置于牌库顶」效果），越靠前越先抽到（L4） */
  topKnown: DeckKnownCardVM[];
  /** 我方牌库底已知牌（挖掘置底等，L4） */
  bottomKnown: DeckKnownCardVM[];
  /**
   * 我方牌库整体变形 / 送进虚空（B2-16：Envoy of the Glade、Irida Sinseeker、牌库内变形）：
   * 逐张剩余与抽牌概率不再可信，渲染层降级（剩余按上界显示、不给概率）。本局粘性。
   */
  modelTainted?: boolean;
}

/** 卡组分析结果（analyze-deck IPC / deckAnalysis.analyzeDeck） */
export interface DeckAnalysis {
  /** 法力曲线：0–6 费各一桶，索引 7 为 7+ 费；主卡组 + 备牌区合计，未知卡不计入 */
  curve: number[];
  types: { minion: number; spell: number; weapon: number; location: number };
  rarity: { common: number; rare: number; epic: number; legendary: number };
  /** 合成尘总成本（CORE / EVENT 计 0） */
  dust: number;
  runes: { blood: number; frost: number; unholy: number };
  /** 卡牌库查不到的张数（不进曲线 / 类型 / 尘） */
  unknownCards?: number;
  /** 备牌区单列（UI 可区分显示）；无备牌区时缺省 */
  sideboard?: { cards: number; curve: number[]; dust: number };
}

export interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

export interface PossibleCardVM {
  cardId: string;
  name: string;
  cost: number;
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
  /** 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合） */
  turnsInHand?: number;
  /** 锻造完成 */
  forged?: boolean;
  /** 从我方偷到对手手牌 */
  stolen?: boolean;
  /** 创建者 RELATED / token 池：未知生成牌的可能身份 */
  possibleCards?: PossibleCardVM[];
  /** 噩梦礼品（DARK_GIFTS）池或本身是礼品 */
  gift?: boolean;
  /** 已揭示手牌的机制标记（嘲讽/亡语等）；文案键见 shared/cardMarkers MARKER_I18N */
  markers?: TrackedMechanic[];
  /** ATTACHED 附魔（对手手牌上的 buff） */
  buffs?: { cardId: string; name: string }[];
  /** Firestone 具名生成池（CONCOCTIONS / 动物伙伴等） */
  poolKey?: string;
  /** 对手把这张牌「预备」过（PREPARE_REVEALED，B2-20）：下回合它会减费 */
  prepared?: boolean;
}

export interface OppSummonedVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 创建者卡牌 id（有 CREATOR 时） */
  creatorCardId?: string;
  /** 创建者卡名（如「由 兽群呼唤 生成」），拿不到时为空 */
  creatorName?: string;
  /** 创建者可能生成的牌（不只标「衍生物」） */
  possibleCards?: PossibleCardVM[];
  gift?: boolean;
  markers?: TrackedMechanic[];
}

/**
 * 牌库中身份已知的一张牌（L3/L4）。source 是知道它的原因；position 只在效果
 * 显式指定了牌库顶 / 底时给出 'top' / 'bottom'，其余为日志里的原始序号。
 */
export interface DeckKnownCardVM extends CardLiteVM {
  source: 'reveal' | 'joust' | 'copied' | 'shuffledByMe' | 'dredge';
  position?: 'top' | 'bottom' | number;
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
  /** 持有模型用的未知来源手牌张数；不可信时为 0 */
  /** 持有模型未结算池（remaining 总和）；不可信时为 0 */
  /** 本地原型匹配结果（疑似套路） */
  archetype?: { name: string; matchedCount: number; confidence?: number; ambiguous?: boolean };
  /** 未导入对手卡组时：命中原型的核心卡（已见/未见） */
  guess?: (CardLiteVM & { seen: boolean })[];
  /** 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填 */
  history?: { wins: number; losses: number };
  /**
   * 对手牌库中身份已知的牌（L3）：揭示 / 斗蛐蛐 / 复制 / 我方洗入。
   * 与 deck（导入卡组剩余推算）独立——即便没导入卡组码也可能有已知牌。
   */
  deckKnown: DeckKnownCardVM[];
}

export interface SecretCardVM {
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

export interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
  /** 身份已知的对手奥秘（我方奥秘被偷等）；不参与候选池淘汰点击。 */
  known?: CardLiteVM[];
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
  /** 对手墓地机制池（可复活 / 亡语 / 鱼人）；三池皆 0 时缺省 */
  oppPools?: GravePoolsVM;
}

/** 场上随从（入场序号 = 亡语触发顺序近似） */
export interface BoardMinionVM {
  entityId: number;
  cardId: string;
  name: string;
  cost: number;
  playIndex: number;
  atk?: number;
  /** 剩余生命 HEALTH−DAMAGE */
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
  /** 泰坦已用技能数 0–3 */
  titanUsed?: number;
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
  /** 调度展示牌 ZONE_POSITION；贴牌舞台按此对齐，缺省则按费用排 */
  pos?: number;
}

export interface DynamicRelatedVM {
  kind: 'sideboard' | 'affected' | 'drawpool' | 'oracle' | 'genpool';
  oracleKind?: 'tess' | 'mixtape' | 'held3' | 'fizzle' | 'macaw';
  /** 减费 / 牌库加成：有值时弹层用专用标题 */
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

export interface CardDetailVM {
  card: CardLiteVM | null;
  /** 会产生这张牌的母卡（本卡为衍生物时） */
  parents: CardLiteVM[];
  /** 本卡产生的衍生物 / 相关卡 */
  related: CardLiteVM[];
  /** 官网金色卡图 */
  goldImage?: string;
  /** 当前品质官网插画 URL（金色/钻石/异画） */
  premiumImage?: string;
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
  /** 下回合过载（OVERLOAD_OWED） */
  myOverloadOwed: number;
  oppOverloadOwed: number;
  /** 本回合锁定法力（OVERLOAD_LOCKED） */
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
  /** 本局已用英雄技能次数（NUM_TIMES_HERO_POWER_USED_THIS_GAME） */
  myHeroPower: number;
  oppHeroPower: number;
  /** 本局已打出随从的不重复种族（万灵节） */
  myTribes: string[];
  oppTribes: string[];
  /** 本职业非中立牌打出次数（Lightray 等） */
  myClassPlayed: number;
  oppClassPlayed: number;
  /** 克苏恩攻/血加成（CTHUN_*_BUFF，展示时 +6） */
  myCthunAtk: number;
  myCthunHp: number;
  oppCthunAtk: number;
  oppCthunHp: number;
  /** 已召唤青玉次数（JADE_GOLEM；下一次体积 = n+1） */
  myJade: number;
  oppJade: number;
  /** 迦拉克隆祈求次数（INVOKE_COUNTER） */
  myGalakrond: number;
  oppGalakrond: number;
  /** 破碎的克苏恩已集齐件数 0–4 */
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
  /**
   * 该侧手牌里深渊诅咒伤害合计（回合开始结算）。
   * 手牌有诅咒但缺 TAG_SCRIPT_DATA_NUM_1 时缺省（整侧隐藏，不默认 1）。
   */
  myAbyssalCurse?: number;
  oppAbyssalCurse?: number;
  myImbue: number;
  oppImbue: number;
  /** 星舰发射减费（STARSHIP_LAUNCH_COST_DISCOUNT） */
  myStarship: number;
  oppStarship: number;
  /** 本局已打出奥秘（SECRET mechanic） */
  mySecrets: number;
  oppSecrets: number;
  mySecretsSynergy?: boolean;
  oppSecretsSynergy?: boolean;
  /** 本局已打出神圣法术 */
  myHoly: number;
  oppHoly: number;
  myHolySynergy?: boolean;
  oppHolySynergy?: boolean;
  /** 场上星舰零件（STARSHIP mechanic 随从） */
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
  // ---- 2025–26 新机制计数器（B2-21）：缺省即 0 / 空 / false，只在非零 / 非空 / 为真时下发 ----
  /** 兆示层数（HERALD_COLOSSAL_AMOUNT） */
  myHerald?: number;
  oppHerald?: number;
  myHeraldSynergy?: boolean;
  oppHeraldSynergy?: boolean;
  /** 上一回合打出的种族 / 施放的学派（Kindred 的激活条件） */
  myKindredRaces?: string[];
  oppKindredRaces?: string[];
  myKindredSchools?: string[];
  oppKindredSchools?: string[];
  myKindredSynergy?: boolean;
  oppKindredSynergy?: boolean;
  /** 时空大盗拉法姆：已打出的不同拉法姆张数（满 9 张即斩杀） */
  myRafaam?: number;
  oppRafaam?: number;
  myRafaamSynergy?: boolean;
  oppRafaamSynergy?: boolean;
}

/** 场上持续物：武器 / 任务进度 / 地标 */
export interface EffectVM {
  cardId: string;
  name: string;
  cost: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
  /** 武器：当前耐久 = durability - damage */
  durability?: number;
  damage?: number;
  /** 武器当前攻击 */
  atk?: number;
  /** 地标：剩余冷却回合 */
  cooldown?: number;
  /** 地标：剩余使用次数（TAG_SCRIPT_DATA_NUM_1，>0 才有） */
  uses?: number;
}

export interface EffectsVM {
  mine: EffectVM[];
  opp: EffectVM[];
}

/** 本局仍在场上改变对局的牌（任务/地标/传说随从/泰坦）；无则 null */

/** 战绩/剪贴板里的战棋随从快照（字段与模拟器载荷对齐） */
export interface MatchBgCombatMinion extends BgMinionTraits {
  cardId: string;
  name?: string;
  atk: number;
  health: number;
  // 以下字段与 BgMinionTraits 逐字重复（类型一致，TS 允许重声明）。E-14 的「第二波删除」没有排进任何批次；
  // D-1（契约改由 Rust ts-rs 生成、前端 import，WP-2D）落地时随生成物一并收口，届时删掉这段手写重复（C3-18）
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
  /** 盘面导出 v2（B-10）：附加效果 cardId，pro 引擎 enchantments 来源 */
  enchantCardIds?: string[];
}

export interface MatchBgCombat {
  mine: MatchBgCombatMinion[];
  opp: MatchBgCombatMinion[];
  myHero?: string;
  oppHero?: string;
  myTier?: number;
  oppTier?: number;
  /** 盘面导出 v2（B-10）：有效生命（生命 + 护甲）、本局异常、可用部落 */
  myHealth?: number;
  oppHealth?: number;
  anomaly?: string;
  availableRaces?: string[];
}

/** 酒馆战棋：阵容中的单张随从（含战斗属性；旧客户端可忽略新字段） */
export interface BgBoardCardVM extends BgMinionTraits {
  cardId: string;
  name: string;
  /** 与 BgMinionTraits.cost 同义，这里收窄为必填 */
  cost: number;
  atk?: number;
  health?: number;
  // 以下字段与 BgMinionTraits 逐字重复（类型一致，TS 允许重声明）。E-14 的「第二波删除」没有排进任何批次；
  // D-1（契约改由 Rust ts-rs 生成、前端 import，WP-2D）落地时随生成物一并收口，届时删掉这段手写重复（C3-18）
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
  /**
   * 挂在该随从上的附魔 cardId（磁力 / 临时亡语等）。
   * 来自 enchParent→enchCards；上限 8，供 pro 引擎 enchantments 建模。
   */
  enchantCardIds?: string[];
  /**
   * B5：与 enchantCardIds **逐下标对齐**的 TAG_SCRIPT_DATA_NUM_1（引擎
   * BoardEnchantment.tagScriptDataNum1，如「获得 +N/+N」类附魔的 N）。
   * 读不到的位置为 0。长度不等于 enchantCardIds 时整体丢弃（宁可不传也不错配）。
   */
  enchantScriptNums?: number[];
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
  /** 本次结果实际完成的模拟局数；Rust 宿主不移植模拟（裁决 R1），恒缺省。 */
  iterations?: number;
  unknown?: number;
  engine?: 'pro' | 'basic';
  cardsFetchedAt?: number;
  cardsStale?: boolean;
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
  /** 最优站位：原输入 mine 的下标排列；缺省表示未搜索 */
  bestMine?: number[];
  /**
   * B3：bestMine 是**启发式**结果——候选由简化引擎低迭代打分筛出（它不建模亡语召唤 /
   * 光环 / 开战，而站位价值主要来自这些机制），官方引擎只复评前几名。
   * UI 必须据此说明排序仅供参考，不得让用户以为是穷举最优。
   */
  bestMineHeuristic?: boolean;
  /** B-01：pro 引擎失败 / 超时后的 basic 回退（已跑满迭代），UI 应标注 */
  proFallback?: boolean;
  /** B-08：伤害上限口径未知（英雄生命不全）：pro 未封顶、basic 隐藏致死率，UI 应标注 */
  damageCapUnknown?: boolean;
  /**
   * 官方引擎的一局样本回放摘要（includeOutcomeSamples）：按占比最高的结局取一局，
   * 压成「谁打谁 / 掉多少血 / 谁死了」的扁平步骤表。UI 折叠展示。
   */
  sample?: BgSimSampleVM;
}

/** 样本回放的单步 */
export interface BgSimSampleStepVM {
  type: string;
  source?: string;
  target?: string;
  damage?: number;
  deaths?: string[];
}

/** 一局样本回放摘要 */
export interface BgSimSampleVM {
  outcome: 'won' | 'lost' | 'tied';
  steps: BgSimSampleStepVM[];
  /** 步骤被截断（原始动作数超过上限） */
  truncated?: boolean;
}

/**
 * B4：模拟输入中被默认值顶替的未知项。
 * 'oppGlobalInfo' 是结构性未知：对手招募阶段日志不可见，其引擎全局计数恒为 0。
 */
export type BgSimUnknownInput =
  'myTier' | 'myHealth' | 'myHero' | 'oppTier' | 'oppHealth' | 'oppHero' | 'oppGlobalInfo';

/** 英雄选择阶段的候选行：身份 + 云端场均（字段与 BgHeroVM 的云端段同名，便于共用合并函数） */
export interface BgHeroPickVM {
  heroCardId: string;
  name: string;
  /** Firestone 公开统计：场均名次（可选） */
  avgPlace?: number;
  /** Firestone 公开统计：前四率百分比 0–100（可选） */
  top4Pct?: number;
  /** Firestone 公开统计：冠军率百分比 0–100（可选） */
  top1Pct?: number;
  /** Firestone 公开统计样本量 */
  cloudN?: number;
}

/** 酒馆战棋：单个英雄行 */
export interface BgHeroVM {
  heroCardId: string;
  name: string;
  /** 展示用剩余生命（HEALTH − DAMAGE，不含护甲） */
  health: number;
  armor: number;
  /**
   * 有效生命（生命 − 伤害 + 护甲）。由主进程用与自动模拟、存活判定同一套算法算出，
   * 手动模拟的生命输入应优先用它；生命未知或已出局时缺省。
   */
  effectiveHealth?: number;
  techLevel?: number;
  place?: number;
  /** 当前本地玩家；用于重摆时选择正确英雄/等级/生命 */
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
  /** 该英雄的英雄技能 cardId（日志 HERO_POWER 实体；D5，供模拟输入与展示） */
  heroPowerCardId?: string;
  /** 该英雄在场的任务奖励 cardId（日志 BATTLEGROUND_QUEST_REWARD；D5） */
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
  /**
   * 当前模拟器不能可靠覆盖的模式；存在时禁止自动模拟与手动重摆。
   * 'anomaly' = 本局异常不在官方引擎白名单内（P0-2 fail-close）。
   * 'unsupported' = 本构建根本不提供战斗模拟（Rust 版用户定案，
   * docs/rust/00-架构与阶段.md §0.1）；此时 sim* 其余字段一律缺省。
   */
  simUnsupportedReason?:
    'duo' | 'trinket' | 'dark-gift' | 'anomaly' | 'mega-windfury' | 'unsupported';
  /**
   * B2：导致 `simUnsupportedReason==='trinket'` 的具体饰品（官方引擎 cardMappings 无实现）。
   * 引擎卡表尚未就绪导致的保守 fail-close 不填——那属于「未知」，不该点名某张牌。
   */
  simUnsupportedTrinkets?: { cardId: string; name: string }[];
  /**
   * B4：本次模拟里被引擎默认值顶替的未知输入（酒馆等级→1 / 英雄生命→40 /
   * 英雄身份→占位英雄 / 对手全局计数→全 0）。有值即说明结果带系统性偏差，UI 必须明示。
   */
  simUnknownInputs?: BgSimUnknownInput[];
  /**
   * 伤害上限所需上下文；缺省时致死率必须隐藏。
   * partial=true：在场英雄未全部已知生命，但已知存活数 ≥ 5 已足以确定上限（B-08）。
   */
  simContext?: { currentTurn: number; numberOfPlayersAlive: number; partial?: boolean };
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
   * 本局可用部落（GameEntity BACON_SUBSET_* 或内存 AvailableRaces）。
   * 有值时覆盖 seenRaces 作为部落条权威来源。
   */
  availableRaces?: string[];
  /**
   * 差一张三连（场+手，不含商店）。同 base cardId 恰好 2 只非金色随从。
   * 战斗收集中冻结为上一快照。
   */
  triplesNear?: { cardId: string; name: string }[];
  /** 当前金币（RESOURCES，仅战棋） */
  gold?: number;
  /** 下回合金币净调整：BACON_PLAYER_EXTRA_GOLD_NEXT_TURN − BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN（B3-16） */
  goldNext?: number;
  bloodGemAtk?: number;
  bloodGemHealth?: number;
  /** 本局英雄有效生命曲线（按回合） */
  hpCurve?: { turn: number; mine: number; opp?: number }[];
  /** 鲍勃商店随从（控制者为 Bob） */
  shop?: CardLiteVM[];
  /**
   * 官方榜命中的对手 MMR；未命中或缺网缺省。
   * B9：approx=true 表示只按 `#` 前昵称匹配上（公开榜不返回 discriminator，现实中几乎恒为真），
   * UI 必须标「疑似」，不得把可能张冠李戴的分数当事实。
   */
  oppMmr?: { name: string; rating: number; rank?: number; approx?: boolean }[];
  /**
   * 英雄选择阶段的候选英雄（叠云端 avgPlace/top4/top1）。
   * 只在选人阶段有值；选定后清空。云端字段由 main 的 mergeBgHeroCloudStats 注入。
   */
  heroPicks?: BgHeroPickVM[];
}

/** 战棋随从池浏览器；非战棋对局为 null */
export interface BgPoolVM {
  tiers: {
    tier: number;
    minions: {
      cardId: string;
      name: string;
      races: string[];
      /** B1：**我方当前占用**的份数（金卡算 3），不是「本局见过的份数」 */
      seen?: number;
      /** 份数表未知（表外等级）或口径不可信（见 remainingDoubt）时缺省 */
      remaining?: number;
    }[];
  }[];
  /**
   * B1：「余 n」口径不可信的原因（有值时隐藏数字并说明）。'duo' 为保留值：D-16 核对后 Duo 份数表
   * 与单人相同，主进程已不再产生它。
   */
  remainingDoubt?: 'duo';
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
  /** STEP=BEGIN_MULLIGAN 期间为 true；进入 MAIN_* 回合后清除 */
  duringMulligan?: boolean;
  /**
   * 本局 pending 事件缓冲曾溢出丢最旧（P3-25，超长 catchup + 极晚 localPlayer）：
   * 回放后的对局视图可能不完整，渲染层应显示警示。
   */
  pendingOverflow?: boolean;
  /**
   * 本局 localPlayer 至今未解析（L-23）：事件仍在环形缓冲里等待，面板为空不是没牌。
   * 弱启发（仅我方手牌带身份）解析成功后清除；启发与解析器结论冲突时保留并告警。
   */
  localUnresolved?: boolean;
  /** 日志无法完整跟踪的模式；有值时 UI 只提示、不造假面板 */
  unsupportedMode?: 'mercenaries';
  /** 构筑英雄剩余生命（HEALTH−DAMAGE）；战棋或缺标签缺省 */
  myHeroHp?: number;
  myHeroArmor?: number;
  oppHeroHp?: number;
  oppHeroArmor?: number;
  /** 构筑剩余法力（RESOURCES − RESOURCES_USED）；战棋走金币，不填 */
  myMana?: number;
  oppMana?: number;
  /** 本回合法力水晶数（RESOURCES） */
  myManaMax?: number;
  oppManaMax?: number;
  /** 构筑英雄当前攻击（武器 + 增益） */
  myHeroAtk?: number;
  oppHeroAtk?: number;
  /** 当前法术伤害（CURRENT_SPELLPOWER） */
  mySpellPower?: number;
  oppSpellPower?: number;
  /** 本局开始墙钟（epoch ms）；catchup / 非对局时缺省 */
  matchStartedAt?: number;
  /**
   * 本局打出序列已超长被截断（L9）：依赖「最早打出」的生成池条件不再可全信，
   * UI 据此标注不确定。正常对局缺省。
   */
  playTimelineTruncated?: true;
}

/** 发现/选择助手：当前 EntityChoices 候选 */
export interface DiscoverCardVM {
  cardId: string;
  name: string;
  cost: number;
  /** 竞技场发现：出现在 Firestone discover/latest 池里 */
  inArenaPool?: boolean;
  /** 构筑云统计抽到胜率 0–100；样本不足缺省 */
  wr?: number;
  wrN?: number;
}

export interface DiscoverVM {
  sourceCardId?: string;
  sourceName?: string;
  cards: DiscoverCardVM[];
}

/** 今日会话摘要 */
export interface SessionRecapVM {
  wins: number;
  losses: number;
  tied: number;
  streak?: { result: 'WON' | 'LOST'; count: number };
  bgGames: number;
  bgAvgPlace?: number;
  /** 今日名次墙：下标 0=第1名 次数，长度最多 8 */
  bgPlaces?: number[];
  bgTop1?: number;
  bgTop4?: number;
  /** 今日首末局官方/内存段位差；缺样本缺省 */
  bgRatingDelta?: number;
  /** B3-11：上面的 bg* 只算单人局；Duo（名次 1–4、独立的 Duo 分）另起一桶，没有 Duo 局时全部缺省 */
  bgDuoGames?: number;
  bgDuoAvgPlace?: number;
  bgDuoTop1?: number;
  /** Duo 以前二为胜 */
  bgDuoTop2?: number;
  bgDuoRatingDelta?: number;
}

/**
 * 本地存档问题（D-02 / D-09 / D-01）：损坏已备份、读失败、归档失败、落盘失败。
 * 正常时缺省；状态页据此提示用户（i18n: status.storeIssue.*）。backup 为备份文件名（同目录）。
 */
export interface StoreIssue {
  store: 'matches' | 'decks' | 'quality' | 'arena' | 'settings' | 'restore';
  kind: 'corrupt' | 'read-error' | 'archive-failed' | 'persist-failed';
  ts: number;
  backup?: string;
  /** 元素级损坏：丢弃条数 / 总条数 */
  dropped?: number;
  total?: number;
  detail?: string;
}

/** DIP（逻辑像素）矩形；与 Tauri 的 LogicalPosition / LogicalSize 同口径 */
export interface DipRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** 炉石窗口显示模式（侧车尽力判定，判不出为 unknown） */
export type HsWindowMode = 'windowed' | 'borderless' | 'fullscreen' | 'unknown';

/** 侧车跟窗快照（DIP）。`updatedAt` 只在内容真正变化时刷新，避免每帧抖动触发广播。 */
export interface HsWindowVM {
  /** 炉石客户区（悬浮层贴合此矩形） */
  client: DipRect;
  /** 所在显示器工作区；侧车未给 monitor 时缺省 */
  monitorWork?: DipRect;
  /** 炉石是否在前台；侧车未给时缺省（未知不隐藏，fail-open） */
  foreground?: boolean;
  minimized?: boolean;
  mode?: HsWindowMode;
  /** GetDpiForWindow，96 = 100% */
  dpi?: number;
  /** 主进程收到该快照的时刻（epoch ms） */
  updatedAt: number;
}

export interface HsVM {
  appVersion?: string;
  hsPath?: string;
  logsDir?: string;
  scene?: string;
  processRunning: boolean;
  /** 进程探测失败（权限/WMI 等）；成功探测后清掉 */
  processDetectionError?: boolean;
  /** 写入 log.config 之后炉石仍需重启（F2-01：按炉石进程创建时间与写入时间判定，不再自证） */
  logConfigChanged?: boolean;
  logConfigError?: string;
  /** 炉石在跑过了宽限期、最新会话目录里却没有对局日志（F2-01）；正常时缺省。i18n: logConfig.silent */
  logsSilent?: boolean;
  /** 设置里的自定义安装目录没被采用的原因码（F2-05）；未设置或合格时缺省。i18n: settings.hsPath.reject.* */
  hsPathRejected?: 'shape' | 'missing' | 'notHs';
  /** 日志摄入故障（某日志追赶超预算被跳过 / 本局解析异常超阈值）；正常时缺省。i18n: status.logIngestError */
  logIngestError?: string;
  /**
   * 常驻循环健康度（AR-05）：日志轮询 / 穿透 / 内存读取 / 引擎定时器 / 跟窗 / 进程探测。
   * `restarts` 是各循环 panic 后被退避重启的累计次数；`loops[].lastTickAt` 是最近一次成功一拍的
   * 时间（epoch ms，按 5 s 取整——原值每 16 ms 变一次会让热帧去重失效），从未跑过的缺省。
   * i18n: status.loopRestarts
   */
  loopHealth?: {
    restarts: number;
    loops: { name: string; lastTickAt?: number; restarts: number }[];
  };
  /** 检测到的新版本号（如 v1.2.3）；无更新时为 undefined */
  updateAvailable?: string;
  /** 最近一次更新检查失败原因（超时/网络/解析）；成功后清掉，不弹窗打扰用户 */
  updateCheckError?: string;
  /** 更新源（UPDATE_REPO）是否已配置；false 时更新检查为禁用态 */
  updateSourceConfigured: boolean;
  /** 全局热键注册失败的加速键串（被其它程序占用等）；成功/未配置时缺省。i18n: status.hotkeyRegisterFailed */
  hotkeyRegisterError?: string;
  /** 开机自启设置写入失败信息；成功后缺省。i18n: status.autoLaunchFailed */
  autoLaunchError?: string;
  /**
   * 战绩落库受控重试队列（T-02/T-04）：retrying=仍在重试（含上次退出 spill 到
   * pending-matches.json 后本次启动重投的）；failed=已判永久失败、不再重试；
   * spillError=spill 文件读/写失败原因。队列为空且无错误时缺省。i18n: status.pendingMatches
   */
  pendingMatchWrites?: { retrying: number; failed: number; spillError?: string };
  /** 战绩 / 卡组库 / 品质档案的存档问题；无问题时缺省。i18n: status.storeIssue.* */
  storeIssues?: StoreIssue[];
  /**
   * 本次启动「从备份恢复」的换入结论（B4-08）：渲染层按 ts 只 toast 一次；本次启动没有待换入的恢复时缺省。
   * i18n: status.restoreNotice.*
   */
  restoreNotice?: {
    kind: 'applied' | 'deferred' | 'failed' | 'discarded';
    files: number;
    attempts: number;
    error?: string;
    ts: number;
  };
  /** OBS WebSocket 是否已连接（Identified） */
  obsConnected?: boolean;
  /**
   * OBS 端存在非本端启动的录像（P3-28）：本应用想录但按所有权对账不认领、不打断，
   * 用户可能误以为在录——true 时 UI 应提示。未启用 OBS 时缺省。
   */
  obsForeignRecording?: boolean;
  /** OBS 认证失败（缺密码/错密码）；设置变更后清掉。i18n: status.obsAuthFailed */
  obsAuthError?: string;
  extraDeckWindowReady?: boolean;
  /** Twitch IRC 机器人是否已连接 */
  twitchConnected?: boolean;
  /** Twitch 登录失败原文（凭据错误时已停重连）；未启用 / 未失败时缺省。i18n: status.twitchAuthFailed */
  twitchAuthError?: string;
  /** OBS 地址为非本机且未 opt-in 远程连接而被拒连；未启用 OBS 时缺省。i18n: status.obsRemoteBlocked */
  obsRemoteBlocked?: boolean;
  /**
   * OBS 浏览器源 HTTP 服务是否已就绪：undefined=功能关闭 / false=启动失败或尚未监听 /
   * true=已监听。带 token 的完整地址不再随 state 广播，主窗口经 getHttpOverlayUrl() 按需获取。
   */
  httpOverlayReady?: boolean;
  /**
   * http-overlay.token 曾持久化但本机解不开（跨机器恢复的 safeStorage 密文）而被重新生成，
   * OBS 浏览器源旧地址已失效；未启用或未发生时缺省。i18n: status.httpOverlay.tokenReset
   */
  httpOverlayTokenReset?: boolean;
  /** Firestone 数据源自报更新时间（epoch ms）；未提供时缺省，不能用抓取时间冒充 */
  cloudStatsUpdatedAt?: number;
  /** 本地最近一次成功抓取时间；状态页用它判断拉取完成，与 sourced 时间分开 */
  cloudStatsFetchedAt?: number;
  /**
   * 全部端点 stale 回落时，所用那份过期缓存的落盘时间。与 fetchedAt 严格分离：
   * 它不是抓取时间，状态页应按「离线缓存（缓存于 …）」措辞展示，不得当作「更新于 …」。
   */
  cloudStatsStaleAt?: number;
  /** 实验性只读内存侧车状态；未启用时缺省 */
  memReader?: {
    attached: boolean;
    scene?: number;
    rank?: string;
    bgRating?: number;
    /** 战棋 Duo 分（内存 DuosRating，B3-11）；Duo 局的战绩取它而不是单人分 */
    bgDuosRating?: number;
    arenaChoices?: string[];
    arenaPackages?: string[][];
    arenaPackagePopup?: string[];
    error?: string;
    offsetsSuspect?: boolean;
    /** 炉石窗口当前悬停卡；侧车读不到时缺省 */
    hoverCardId?: string;
    /** 内存读到的商店 cardId（有则覆盖日志商店） */
    bgShop?: string[];
    /** 结构化段位（标准/狂野）；展示串仍走 rank */
    rankDetail?: RankDetail;
    /** 内存读到的本局可用部落 TAG_RACE 整型，已映射为种族名 */
    bgRaces?: string[];
    /** 握手上报的侧车版本 / 偏移方案 / 能力清单（诊断包与状态页用；老侧车缺省） */
    sidecarVersion?: string;
    offsetsSchema?: string;
    capabilities?: string[];
    /** 协议 v2 §2：侧车实现（rust）与偏移表来源（embedded / file:<path>） */
    sidecarImpl?: string;
    offsetsSource?: string;
    /**
     * A-01 影响度量：侧车 m_draftDeck 帧按「有/无进行中轮次 × 快照 none/empty/nonEmpty × scene」计数；
     * 低频刷新（约 60 s），用于真机评估是否保留非选秀场景读取（Q6）
     */
    arenaDeckFrameStats?: Record<string, { frames: number; firstTs: number; lastTs: number }>;
    /** 炉石进程在，但打不开（权限被拒：炉石 / 战网以管理员运行或安全软件拦截，F2-10） */
    accessDenied?: boolean;
    /** 选秀期没读到三张候选时的诊断串（类缺失 / 无单例 / 列表尺寸，F2-10） */
    arenaMiss?: string;
  };
  /**
   * 侧车上报的炉石窗口（协议 v2 §4）：矩形已由主进程经 screen.screenToDipRect 转成 DIP。
   * 侧车未启用 / 未声明 hsWindow 能力 / 炉石窗口未找到时缺省——此时悬浮层回落到按显示器铺满。
   */
  hsWindow?: HsWindowVM;
  /**
   * 本地竞技场**全量**轮次数（不限赛季窗口）。
   * 普通模式的侧栏靠它判断「这个人玩不玩竞技场」——只看 arenaSeason（近 30 天）的话，
   * 只在更早赛季打过竞技场、近期战绩里又没有竞技场对局的用户，会看不到那个入口。
   * 与 arenaSeason 同一次记忆化计算，不额外扫盘。
   */
  arenaRunsTotal?: number;
  /** 本赛季本地竞技场摘要（顶层是两种赛制合计；`normal` / `underground` 分列，D-15） */
  arenaSeason?: {
    games: number;
    wins: number;
    losses: number;
    avgWins?: number;
    avgScore?: number;
    highWins: number;
    startTs: number;
    /** 普通竞技场（5 胜 2 负）；本季没有该赛制的轮次时缺省。`highWins` = 满 5 胜的套数 */
    normal?: ArenaSeasonModeVM;
    /** 地下竞技场（12 胜 3 负）；`highWins` = 10 胜以上的套数 */
    underground?: ArenaSeasonModeVM;
  };
  /** 竞技场当前三选一评分；无可靠候选时缺省 */
  arenaOffer?: ArenaOfferVM;
  /** Arena.log SetDraftMode；未读到时缺省 */
  arenaDraftMode?: string;
  /**
   * 卡牌库赛季哨兵（cards.arenaSetsSentinel）：出现仓库未登记的新系列，STANDARD_SETS /
   * ARENA_SETS_* 白名单可能已过期；未降级或卡牌库未加载时缺省。i18n: builder.standardSetsStale
   */
  cardSetsDegraded?: boolean;
  /**
   * 冷启动日志追赶进度（L1）。追赶按 64 KiB 分块让出主线程，跨多个事件循环轮次完成；
   * 期间状态页据此显示进度。空闲时缺省。phase: scan=定位对局锚点 / replay=分块回放。
   */
  catchup?: { phase: 'scan' | 'replay'; bytesDone: number; bytesTotal: number };
}

/** 赛季摘要里某一种赛制的分列（`HsVM.arenaSeason.normal` / `.underground`，D-15）。 */
export interface ArenaSeasonModeVM {
  games: number;
  wins: number;
  losses: number;
  /** 场均胜场（只按已结束的轮次） */
  avgWins?: number;
  /** 高胜套数：普通 = 满 5 胜，地下 = 10 胜以上 */
  highWins: number;
}

export interface CardsDbVM {
  status: 'idle' | 'downloading' | 'ready' | 'error';
  locale: string;
  count: number;
  /** 卡库正文下载进度；仅 downloading 阶段提供，total 缺失时界面只显示已接收字节。 */
  downloadedBytes?: number;
  totalBytes?: number;
  error?: string;
  /** 最近一次衍生关系刷新失败（页码/次数）；成功或从未失败时缺省 */
  relatedError?: { message: string; page?: number; attempts?: number };
  /** 本机 Firestone 解包 related 快照；未加载时缺省 */
  firestone?: { version: string; related: number };
  /**
   * 当前卡名数据的来源（D1）：'bundled' = 还在用随包快照、后台仍在拉最新卡库。
   * 状态页据此区分「离线也能看卡名」与「已联网刷新」，不让快照冒充最新数据。
   */
  source?: 'bundled' | 'cache' | 'network';
  /** 当前数据对应的 HearthstoneJSON build 号（D2 过期判定依据）；未知时缺省 */
  build?: number;
  /**
   * 游戏客户端 build 高于卡库 build 时给出（B2-09 / F2-15）：补丁日卡库落后、新卡会显示成编号，
   * 后台已在刷新；不落后时缺省。i18n: cards.behindGame
   */
  gameBuild?: number;
}

export interface OverlayPos {
  x: number;
  y: number;
}

export interface OverlaySize {
  w: number;
  h: number;
}

/**
 * OverlayPos 的量纲拆分（O-12）：面板位置是像素、主播遮罩位置是 0–1 屏幕比例，
 * 此前共用一个类型只靠渲染层 RATIO_POS_KEYS 区分。可选品牌字段让两者互不兼容，
 * 但普通 `{ x, y }` 字面量仍可赋给任一方（schema 侧 'pos' 产出不受影响）。
 * AppSettings 字段与 settingsSchema 的量纲校验由主进程侧跟进切换。
 */
export interface OverlayPixelPos extends OverlayPos {
  readonly __unit?: 'px';
}
export interface OverlayRatioPos extends OverlayPos {
  readonly __unit?: 'ratio';
}
/** 以像素记忆位置的悬浮层设置键 */
export type OverlayPixelPosKey =
  | 'overlayPosDeck'
  | 'overlayPosOpp'
  | 'overlayPosBg'
  | 'overlayPosArena'
  | 'overlayPosMulligan'
  | 'overlayPosOppHandMarkers';
/** 以 0–1 屏幕比例记忆位置的悬浮层设置键（主播遮罩贴片） */
export type OverlayRatioPosKey = 'overlayPosStreamerMask' | 'overlayPosStreamerMaskBg';

/** 独立面板窗口的位置与尺寸；x/y=-1 表示居中偏移 */
export type ExtraWinBounds = OverlayPos & OverlaySize;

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
  /** 悬浮层模块：对手手牌标记层（贴在游戏对手手牌扇形上，Firestone 口径） */
  showOppHandMarkers: boolean;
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
  /** 我方记牌器主列表：已抽走的牌灰显留在原位（true，默认）还是整行隐藏（false） */
  overlayShowDrawn: boolean;
  /** 卡牌行右端显示「下一抽 %」（超几何；悬停给 2 / 3 抽内累计）。默认开 */
  overlayDrawOdds: boolean;
  /** 悬浮层模块：场上持续物（武器/任务/地标） */
  showEffects: boolean;
  /** 悬浮层模块：场上随从入场序（亡语顺序参考；构筑） */
  showPlayOrder: boolean;
  /** 悬浮层模块：酒馆战棋面板 */
  showBgPanel: boolean;
  /** 战棋本地战斗模拟（简化 Bob's Buddy 估算） */
  showBgSim: boolean;
  /** 悬浮层模块：发现/三选助手 */
  showDiscover: boolean;
  /** 主窗口 / 悬浮层：今日会话摘要 */
  showSession: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: OverlayPixelPos;
  overlayPosOpp: OverlayPixelPos;
  /** 战棋面板位置；{-1,-1} 表示用默认角落 */
  overlayPosBg: OverlayPixelPos;
  /** 竞技场逐 pick 评分面板位置 */
  overlayPosArena: OverlayPixelPos;
  /** 留牌助手贴牌舞台位置；{-1,-1} 表示用默认居中 */
  overlayPosMulligan: OverlayPixelPos;
  /** 对手手牌标记层舞台位置；{-1,-1} 表示用缺省几何（居中方形舞台） */
  overlayPosOppHandMarkers: OverlayPixelPos;
  overlaySizeDeck: OverlaySize;
  overlaySizeOpp: OverlaySize;
  /**
   * 炉石不在前台时隐藏悬浮层（O1）。默认 true：Alt+Tab 出去后面板不该继续盖在别的窗口上。
   * 主播模式（遮罩必须常驻）与悬浮层预览为例外；侧车读不到前台状态时不隐藏（fail-open）。
   */
  overlayHideWhenUnfocused: boolean;
  /** 我方回合开始时任务栏闪烁提醒 */
  notifyTurnFlash: boolean;
  /** 切换悬浮层的全局热键；空字符串=禁用 */
  hotkeyToggleOverlay: string;
  /** 锁定 / 解锁鼠标穿透（O5）；空字符串=禁用 */
  hotkeyToggleLock: string;
  /** 逐面板显隐（O5）：我方卡组 / 对手 / 战棋 / 竞技场；空字符串=禁用 */
  hotkeyPanelDeck: string;
  hotkeyPanelOpp: string;
  hotkeyPanelBg: string;
  hotkeyPanelArena: string;
  /** 切换到卡组库里的下一套卡组；空字符串=禁用 */
  hotkeyNextDeck: string;
  /** 关闭主窗口时最小化到托盘而非退出 */
  minimizeToTray: boolean;
  /** 启动时直接最小化到托盘（需同时开启 minimizeToTray） */
  startMinimized: boolean;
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
  /** 战棋独立窗口 bounds */
  extraWinBgBounds: ExtraWinBounds;
  /** 竞技场独立窗口 bounds */
  extraWinArenaBounds: ExtraWinBounds;
  /** 对局自动联动 OBS 录制（obs-websocket v5） */
  obsEnabled: boolean;
  /** OBS WebSocket 地址 */
  obsUrl: string;
  /** OBS WebSocket 密码（可空） */
  obsPassword: string;
  /**
   * 允许连接非本机 OBS 地址（A-18）。默认 false：密码会派生鉴权材料发往对端，
   * 非 loopback 地址必须用户显式 opt-in 才连；未开时状态页给 hs.obsRemoteBlocked 提示。
   */
  obsAllowRemote: boolean;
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
  /**
   * Twitch OAuth token。内存中是明文；落盘进系统密钥库（Windows 凭据管理器，
   * 非 Windows 走 0600 的 secrets.json），见 REVIEW §3.2「密钥存储」。
   */
  twitchOauth: string;
  /** OBS 浏览器源 HTTP 服务开关 */
  httpOverlayEnabled: boolean;
  /** OBS 浏览器源监听端口（仅 127.0.0.1） */
  httpOverlayPort: number;
  /** 联网拉取 Firestone 公开环境统计（默认开启） */
  cloudStatsEnabled: boolean;
  /**
   * 演示模式（D5）：内置 data/meta-stats.json 是 `_sample: true` 的合成占位数。
   * 默认关闭——云统计关掉时宁可空着留换建议与胜率，也不拿伪造数字上屏；
   * 只有用户显式打开本开关（截图 / 演示）才让样本数据参与显示。
   */
  metaDemoMode: boolean;
  /**
   * 出网代理（M4）：system=跟随系统 / 企业策略 / PAC（默认）；direct=不走代理；
   * manual=用 proxyUrl。Rust 宿主按此建 reqwest 客户端（`hm-app::stores::build_http_client`）。
   */
  proxyMode: 'system' | 'direct' | 'manual';
  /** 手动代理地址，如 http://127.0.0.1:7890 / socks5://127.0.0.1:1080；仅 proxyMode=manual 生效 */
  proxyUrl: string;
  /** 构筑云统计段位切片（白名单） */
  constructedRank: 'legend-diamond' | 'legend';
  /** 构筑云统计时间窗（白名单） */
  constructedTime: 'last-patch' | 'past-seven' | 'past-three';
  /** 战棋英雄统计 MMR 切片（白名单） */
  bgMmrSlice: 'mmr-100';
  /** 战棋英雄统计时间窗（白名单） */
  bgTimeSlice: 'last-patch' | 'past-seven' | 'past-three';
  /** 竞技场云统计时间窗（白名单；上游实测仅这两档，见 cloudSlices.ARENA_TIME_SLICES） */
  arenaTimeSlice: 'last-patch' | 'current-season' | 'past-3' | 'past-7' | 'past-20';
  /**
   * 实验性只读内存侧车（unityspy 风格）。
   * 只读进程内存、不注入、不修改游戏；默认开启。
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
  overlayPosStreamerMask: OverlayRatioPos;
  /** 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 表示用默认位置 */
  overlayPosStreamerMaskBg: OverlayRatioPos;
  /* ───── 外观 / 皮肤（FINAL-SPEC v1.1 §7.5，全部扁平键：assertDataSettingsKnown 只认扁平） ───── */
  /** 当前主题预设 id；`custom:<slug>` 表示用户槽，故是 str 而非 enum */
  skinPreset: string;
  /**
   * 基底明暗；light 时 html[data-base="light"] 生效，悬浮层 alpha 由 JS 钳 ≥.55。
   * `auto` = 跟随系统深浅色，由渲染层在注入 token 前解析成 dark / light。
   */
  skinBase: 'dark' | 'light' | 'auto';
  /** 背景：纯色或图片，二选一 */
  skinBgMode: 'color' | 'image';
  /** 纯色背景色（#rgb / #rrggbb / #rrggbbaa） */
  skinBgColor: string;
  /** 图片背景：`asset:<file>`（随包只读）或 userData/skins 下的 file:// 路径；空串 = 未设置 */
  skinBgImage: string;
  /** 底图色罩强度 .3–.9（三处同值：简单层 range / SETTING_NUM_RANGES / 高级层 image.mask） */
  skinBgMask: number;
  /** 底图模糊 0–20px；只作用于底图自身，不模糊游戏画面 */
  skinBgBlur: number;
  /** 底图铺法 */
  skinBgFit: 'cover' | 'contain' | 'tile';
  /** 强调色（全产品唯一强调色） */
  skinAccent: string;
  /** 职业色表：WoW 职业色 / 卡框色 */
  skinClassScheme: 'wow' | 'frame';
  /** 色盲方案：替换 ok / err / sample 三色（warn 按方案例外处理） */
  skinSemanticScheme: 'default' | 'deuteranopia' | 'tritanopia' | 'high-contrast';
  /** 高级层 token JSON（≤64KB）；只在 validateSkin.ok 时落盘 */
  skinAdvancedJson: string;

  /* ───── 引导与提示（§5.2 / §6.13） ───── */
  /** 五步就绪旅程是否走完；老用户由 v2→v3 迁移置 true */
  onboardingDone: boolean;
  /** 就绪旅程当前步 0–5 */
  onboardingStep: number;
  /** 信息量档位；老用户迁移为 'all'（不改现状） */
  uiMode: 'normal' | 'expert';
  /** 首启信息量改写前的设置快照（≤16KB），供「恢复上次设置」回滚 */
  prevSettingsSnapshot: string;
  /**
   * 悬浮层教练提示已展示次数 0–9。
   * **只由主进程经 IPC `overlayHintShown()` 自增**：悬浮层不在写入白名单里（§7.5）。
   */
  overlayHintsSeen: number;
  /** 更新横幅「永久关闭」记住的版本号 */
  lastSeenVersion: string;

  /**
   * 磁盘 settings.json 版本。缺省视为 v1（历史无版本文件）。
   * 由主进程迁移管线维护，渲染进程不可写。
   */
  settingsVersion: number;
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
  /** 战棋：终局时内存侧车读到的 MMR；缺省表示未读到 */
  bgRating?: number;
  /** 战棋：终局时上次战斗双方阵容（喂模拟器）；旧记录缺省 */
  bgLastCombat?: MatchBgCombat;
  /** 构筑：终局时内存侧车读到的段位；缺省表示未读到 */
  rank?: RankMedal;
  /** 开局先后手；旧记录或缺证据时缺省 */
  coinPlay?: 'coin' | 'play';
}

export interface AppState {
  /** 单调递增序号：宿主桥（tauri/api.ts）/ 渲染端据此丢弃乱序到达的旧快照 */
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
  /** 本局关键牌摘要；无则 null */
  /** 发现/三选；无进行中的选择时为 null */
  discover: DiscoverVM | null;
  /** 今日会话；无战绩时仍给出 0-0 */
  session: SessionRecapVM | null;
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
      wrSliced?: boolean;
      mullKeepSliced?: boolean;
      mullWrSliced?: boolean;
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
    /** 任一云端点降级（网络/结构校验失败）：UI 挂"数据源异常"徽标（P2-20c）。
     *  即使全部端点无数据，云开启且降级时本对象也会以 { degraded: true } 形态存在 */
    degraded?: boolean;
    /**
     * 本地原型库（data/archetypes.json）标注的补丁与上游当前补丁主版本不一致（D12）：
     * 对手原型识别可能整体失准，UI 应提示「原型库待更新」。信息不全时不下结论、不置位。
     */
    archetypesStale?: boolean;
    /** 本地原型库标注的补丁号（如 `36.2`）；只在 archetypesStale 为真时随之下发，供状态页文案填空 */
    archetypesPatch?: string;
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
    /** 竞技场职业梯队（云端 overview）；按胜率降序 */
    arenaClasses?: {
      underground?: { playerClass: string; games: number; wins: number; wr: number }[];
      normal?: { playerClass: string; games: number; wins: number; wr: number }[];
    };
  } | null;
}

/* ---- 自 stats / deckLibrary / arenaPickScore / bgSim 搬入的镜像类型（渲染层同样从本文件取） ---- */

export interface MatchSummaryBucket {
  w: number;
  l: number;
  tied: number;
  total: number;
}

export interface MatchSummary extends MatchSummaryBucket {
  byClass: Record<string, MatchSummaryBucket>;
  vsClass: Record<string, MatchSummaryBucket>;
  months: Record<string, MatchSummaryBucket>;
  byDeck: Record<string, MatchSummaryBucket>;
  /** 先后手（只计写入了 coinPlay 的记录） */
  byCoin: Record<string, MatchSummaryBucket>;
  /** 时长桶 short / mid / long */
  byDuration: Record<string, MatchSummaryBucket>;
  /** 同牌表合并（卡组码文本不同仍算一套） */
  byDeckList: Record<string, MatchSummaryBucket>;
  /** deckCode → 牌表指纹；渲染层用它把多版本码合并到 byDeckList */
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
    /**
     * 名次墙（索引 0..7 = 第 1..8 名的场次），服务端全量口径（stats.summary 与其余 bg 字段
     * 同一遍筛选后填充）；缺省时渲染层退回本地已加载记录并在提示里标明样本范围（R-18）。
     */
    places?: number[];
    heroes: Record<
      string,
      { name: string; games: number; placeN: number; placeSum: number; top4: number; top1: number }
    >;
    /** 前二的场次（B3-11：只在 bgDuo 里填，Duo 以前二为胜） */
    top2?: number;
  };
  /**
   * 战棋 Duo 局（B3-11）：4 队、名次 1–4、以前二为胜；形状同 bg（places 长 4、胜场看 top2）。
   * 上面的 bg 自此只算单人局。没有 Duo 局时缺省。
   */
  bgDuo?: MatchSummary['bg'];
  /** 统计范围（D4）：'active' = 仅活动集，'all' = 含已归档历史；缺省按 'active' 解读 */
  scope?: 'active' | 'all';
}

export interface SavedDeck {
  id: string;
  name: string;
  code: string;
  klass?: string;
  tags: string[];
  notes: string;
  createdAt: number;
  updatedAt: number;
}

export interface ArenaOfferCard {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrKind?: 'deck' | 'drawn';
  n?: number;
  pickRate?: number;
  pickRateHighWins?: number;
  /** Firestone pickRateImpact = 高胜选率 − 0 胜选率（百分点） */
  pickRateImpact?: number;
  offeredN?: number;
  wrLowerBound?: number;
  playedWr?: number;
  playedN?: number;
  /** 入组胜率 − 职业平均（Firestone overlay deckImpact，百分点） */
  deckImpact?: number;
  /** 抽到胜率 − 职业平均 */
  drawnImpact?: number;
  /** 若选这张：职业胜率 + 当前卡组（含这张）平均 impact */
  projectedDeckScore?: number;
  /** 相对已选牌的透明修正（曲线 / 同族 / 重复 / 类型），不进入推荐分 */
  deckAdj?: number;
  rankScore?: number;
  recommended?: boolean;
  synergies?: string[];
  lowData?: boolean;
  /** Firestone overlay：礼包子卡 */
  isPackageCard?: boolean;
  /** 父选项 cardId（三选一里的那张礼包） */
  packageOf?: string;
}

export interface ArenaOfferVM {
  cards: ArenaOfferCard[];
  source: 'memory';
  statsMode?: 'normal' | 'underground';
  /** global = 全职业表；mage 等 = Firestone 职业分表 */
  statsContext?: ArenaStatContext;
  /** 职业平均入组胜率 0–100（Firestone class overview） */
  classWr?: number;
}

/**
 * 战棋本地战斗模拟器（简化版 Bob's Buddy）。
 * 结果仅为「估算」，非完整规则复刻；UI 须标注估算。
 *
 * 【已实现 · 简化模型】
 * - 先手：随从多者先手；数量相同则随机
 * - 攻击者：自左向右轮转；0 攻跳过；风怒同一随从连打两次，超级风怒连打四次
 * - 目标：有嘲讽则只能随机打嘲讽，否则随机打任一
 * - 顺劈：攻击时对目标两侧相邻随从造成等量溅射（剧毒/圣盾同规则；被溅射者不反击）
 * - 圣盾挡一次伤害（含剧毒），碎盾不扣血
 * - 剧毒：未被圣盾挡住且攻击力>0 时秒杀
 * - 复生：死亡后以 1 血复活一次，无圣盾
 * - 双方同时结算伤害，再处理死亡/复生；移除死者时保持相对顺序
 * - 英雄伤害（简化）：获胜方酒馆等级 + 存活随从酒馆等级之和
 *   （随从等级优先真实 techLevel，不可得时用 cost 兜底，见 Fighter.tier）
 *
 * 【明确不模拟】
 * - 亡语召唤 / 亡语效果、战吼、光环、英雄技能
 * - 磁力、免疫、潜行、复生带盾等
 * - 剧毒/毒性以外的特殊击杀、相邻受伤（狂乱/复仇等顺劈连锁同理不触发）、过载类机制
 *
 * 【结果标记】SimResult.engine 恒为 'basic'：本引擎只是估算/占位，
 * UI 应显示「估算中/估算」，精确结果由 bgSimPro（engine:'pro'）覆盖。
 */

export interface SimMinion extends BgMinionTraits {
  cardId: string;
  atk: number;
  health: number;
  // 以下字段与 BgMinionTraits 逐字重复（类型一致，TS 允许重声明）。E-14 的「第二波删除」没有排进任何批次；
  // D-1（契约改由 Rust ts-rs 生成、前端 import，WP-2D）落地时随生成物一并收口，届时删掉这段手写重复（C3-18）
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  /** 毒性：首次实际伤害随从时摧毁该目标，随后失效 */
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  /** 顺劈（如穴居多头蛇）：攻击时溅射目标相邻随从 */
  cleave?: boolean;
  /** 超级风怒：一轮攻击 4 次 */
  megaWindfury?: boolean;
  /** 真实酒馆等级（tracker 从战棋快照填充）；估算英雄伤害时优先于 cost */
  techLevel?: number;
  /**
   * 酒馆等级兜底：引擎用其估算英雄伤害。
   * 真实 techLevel 不可得时由调用方填入 cost。
   */
  cost?: number;
  /**
   * 附加效果 cardId（磁力 / 临时亡语等）。
   * pro 引擎映射为 BoardEntity.enchantments；basic 忽略。
   */
  enchantCardIds?: string[];
  /** B5：与 enchantCardIds 逐下标对齐的 tagScriptDataNum1；长度不符即整体丢弃 */
  enchantScriptNums?: number[];
}

/* ---------------- 共享基础形状（E-08 / E-14；追加于文件末尾，避免移动既有声明） ---------------- */

/** 段位徽章（标准 / 狂野各一份）：league 段位、stars 星数、legend 传奇名次；只在侧车读到时填 */
export interface RankMedal {
  league?: number;
  stars?: number;
  legend?: number;
}

/** 结构化段位：标准 / 狂野；展示串仍走 HsVM.memoryReader.rank */
export interface RankDetail {
  standard?: RankMedal;
  wild?: RankMedal;
}

/**
 * 战棋随从的战斗特征（MatchBgCombatMinion / BgBoardCardVM / SimMinion 的公共部分）。
 * 身材（atk / health）与名字按各形状自行声明（可选性不同），这里只收共同的可选字段。
 */
export interface BgMinionTraits {
  /** 酒馆等级兜底：真实 techLevel 不可得时用 cost 估算英雄伤害 */
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  /** 毒性：首次实际伤害随从时摧毁该目标，随后失效 */
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  /** 真实酒馆等级；估算英雄伤害时优先于 cost */
  techLevel?: number;
  /** 顺劈：攻击时溅射目标相邻随从 */
  cleave?: boolean;
  /** 超级风怒：一轮攻击 4 次 */
  megaWindfury?: boolean;
  /**
   * B5：与 enchantCardIds 逐下标对齐的 TAG_SCRIPT_DATA_NUM_1（引擎
   * BoardEnchantment.tagScriptDataNum1）。长度不符即整体丢弃，不错配到别的附魔上。
   */
  enchantScriptNums?: number[];
  /**
   * 同上，第二个数值（引擎 BoardEnchantment.tagScriptDataNum2）。
   * 两个数一起才构成一对「攻击/生命」：血宝石附魔就是 num1 记攻、num2 记血，
   * 只传 num1 会让引擎按 +N/+0 结算，时光扭曲野猪人一类复制血宝石总量的卡直接算错。
   */
  enchantScriptNums2?: number[];
}

/* ═════════════ 回放与环境卡组（WP-4E / F1-10；两条 IPC 的返回体，不进 AppState） ═════════════ */

/** 回放快照里的一张牌（打出的牌 / 场上随从 / 战棋阵容） */
export interface ReplayCardVM {
  cardId: string;
  name: string;
  /** 随从攻击（场上 / 阵容才有） */
  atk?: number;
  /** 随从剩余生命（HEALTH − DAMAGE） */
  health?: number;
}

/** 回放：一方在某回合结束时的状态（构筑） */
export interface ReplaySideVM {
  /** 英雄剩余生命（不含护甲）；缺标签时缺省 */
  heroHp?: number;
  heroArmor?: number;
  hand: number;
  deck: number;
  /** 法力水晶（RESOURCES） */
  manaMax?: number;
  /** 回合末场上随从（入场序） */
  board: ReplayCardVM[];
  /** 本回合打出的牌（按打出顺序） */
  played: ReplayCardVM[];
}

/** 回放：战棋一轮（商店 + 战斗）结束时的我方状态 */
export interface ReplayBgVM {
  health?: number;
  armor?: number;
  techLevel?: number;
  /** 当时的排行榜名次 */
  place?: number;
  /** 本轮战斗开始时的我方阵容 */
  board: ReplayCardVM[];
  /** 本轮交手的对手英雄名 */
  opponent?: string;
}

/** 回放的一个快照：构筑是一个日志回合（半回合）结束时，战棋是一轮结束时 */
export interface ReplayTurnVM {
  /** 日志 TURN（构筑是半回合计数；战棋是本轮战斗的 TURN） */
  turn: number;
  /** 游戏回合（双方各走一次 = 1；战棋 = 第几轮） */
  round: number;
  /** 本回合行动方（战棋恒 me） */
  side: 'me' | 'opp';
  me: ReplaySideVM;
  opp: ReplaySideVM;
  /** 战棋专有部分；构筑缺省 */
  bg?: ReplayBgVM;
}

/** `get-match-replay` 的回放体：本机保存的 Power.log 片段经 hm-core 重放得出 */
export interface MatchReplayVM {
  bgMode: boolean;
  turns: ReplayTurnVM[];
  gameType?: string;
  /** WON / LOST / TIED；片段里没有结算时缺省 */
  result?: string;
  /** 战棋最终名次 */
  bgPlace?: number;
  /** 片段保存时超出上限被截断（后半局缺失） */
  truncated?: boolean;
  /** 快照数到了上限，之后的回合没有列出 */
  turnsCapped?: boolean;
  /** 重放的日志行数 */
  lines: number;
  /** 文字战报（本地逐回合叙述，不含 AI；按界面语言） */
  report: string[];
}

/** 环境卡组一条（`get-meta-decks`；Firestone 公开统计，D-11 自用口径） */
export interface MetaDeckVM {
  deckCode: string;
  /** 大写职业码（与 MatchRecord.myClass 同口径） */
  klass: string;
  /** 上游原型 id；缺省为 0 */
  archetypeId: number;
  /** 上游原型名（英文短名，如 dragon-warrior）；缺省为空串 */
  archetypeName: string;
  /** 胜率 0–100 */
  winrate: number;
  games: number;
}

/** `get-meta-decks` 的返回体（ok 时的 data） */
export interface MetaDecksVM {
  decks: MetaDeckVM[];
  /** standard / wild */
  format: string;
  /** 段位切片（云统计设置里的构筑段位） */
  rank: string;
  /** 时间窗切片（云统计设置里的构筑时间窗） */
  time: string;
  /** 数据源自报的更新时间（epoch ms） */
  updatedAt?: number;
  /** 本地抓取 / 缓存落盘时间（epoch ms） */
  fetchedAt: number;
  /** 网络失败、用的是过期缓存 */
  stale: boolean;
  /** 数据来源标注（恒 firestone） */
  source: string;
}
