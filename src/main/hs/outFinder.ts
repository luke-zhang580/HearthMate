/**
 * OutFinder 式生成/发现池：查询卡 → 符合规则的确定集合。
 * `source` 缺省为收藏；牌库/手牌/已亡/对手已亡/对手牌库/对手职业/本局已打出/对手已打出/本局弃牌为对局内集合。
 * 不是抽牌池剩余过滤器（见 DRAW_POOL_RULES），也不是 Oracle 已观测集合（见 ORACLE_RULES）。
 * id 不含 CORE_/VAN_（查询时归一化，大小写不敏感）。无名称启发式；无规则则调用方隐藏。
 *
 * Discover 默认池：玩家职业 + 中立。anyClass 才跨职业；classOnly 仅本职业不含中立。
 * poolClasses 为固定职业集合（不含中立），不看玩家职业。
 * 职业未解析且非 anyClass / poolClasses 时不猜测。
 * 复刻 ID（WON_/Core_ 等）单独入表，不把未核实的同名卡猜进来。
 */
import { stripSetPrefix } from '../../shared/cardId.js';
import { GENERATED_GENPOOL, GENERATED_GENPOOL_VERIFIED } from './genPoolGenerated';
import { ruleTable, type RuleTable } from './ruleMeta';

export interface GenPoolFilter {
  type?: 'MINION' | 'SPELL';
  /** 多类型（如三职业 Discover 的随从/法术/武器，排除英雄） */
  types?: readonly string[];
  mechanic?: string;
  race?: string;
  spellSchool?: string;
  rarity?: string;
  cost?: number;
  minCost?: number;
  maxCost?: number;
  /** 精确攻击力（如 Jepetto 的 1 攻已打出随从） */
  attack?: number;
  /** 攻击力下限（如 Giant Anaconda 从手牌召唤 ≥5 攻） */
  minAttack?: number;
  /** 精确生命值（如 Jepetto 的 1 血已打出随从） */
  health?: number;
  /**
   * 缺省 true：Discover 不会发现来源卡自身（游戏规则）。
   * 随机生成 / 召唤 / 施放（Add a random …）可以产生自身（BOT_533 自己就是元素），
   * build-genpool.mjs 对非 Discover 子句一律写 excludeSelf: false（C-06）。
   */
  excludeSelf?: boolean;
  /** true：不限职业；缺省为玩家职业+中立 */
  anyClass?: boolean;
  /** true：仅玩家职业，不含中立（如 Wandmaker） */
  classOnly?: boolean;
  /**
   * 固定职业集合（如 Gadgetzan 三职业 Discover），不含中立。
   * 有此字段时不看玩家职业，也不走 anyClass / classOnly。
   */
  poolClasses?: readonly string[];
  /** collectible 缺省；deck/hand/died/oppDied/oppDeck/oppClass/played/oppPlayed/discarded 为对局内集合 */
  source?:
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
  /** true：其他职业牌，不含中立、不含玩家职业（如 Reconnaissance） */
  excludePlayerClass?: boolean;
  /** OR 子池（如 Beast / Secret / weapon）；命中任一即可 */
  any?: readonly GenPoolFilter[];
  /** Choose One 等互斥分支，分别展示 */
  branches?: readonly { label: string; filter: GenPoolFilter }[];
  /** 仅本回合阵亡（依赖墓地记账的 diedTurns；缺回合则排除） */
  diedThisTurn?: boolean;
  /** 仅「你的上一个回合之后」阵亡：对手回合 + 当前你的回合（依赖 diedTurns） */
  diedAfterMyLastTurn?: boolean;
  /** 仅保留当前匹配集合里费用最高的那些（并列都留） */
  highestCost?: boolean;
  /** 按费用降序取前 N 张不同卡（并列按名称）。用于「三只最高费嘲讽」 */
  highestDistinct?: number;
  /** 仅保留匹配集合里最后阵亡的那一张（并列 lastSeq 都留；缺序号则排除） */
  lastDied?: boolean;
  /** 仅本局我方打出时间线上最后一张匹配牌（跳过查询卡自身；无时间线则空） */
  lastPlayed?: boolean;
  /** 仅时间线上第一张匹配牌（可与 playedThisTurn 合用；无时间线则空） */
  firstPlayed?: boolean;
  /** 仅当前回合时间线上的已打出（依赖 playTimeline.turn；无时间线则空） */
  playedThisTurn?: boolean;
  /** 仅该侧上一回合时间线上的已打出（我方回合看 turn-2，对方回合看 turn-1；尚无上一回合则空） */
  playedLastTurn?: boolean;
  /** 至少有一个随从种族（「每类型各一只」的候选池，不猜具体哪一只） */
  hasRace?: boolean;
  /**
   * 精确卡 ID（含不可收藏 token）。走 cardsDb.get，不走 collectiblePool / 格式裁剪。
   * 用于 Discover 固定 token 集（如 Tavish Improved Secrets），不要把别套 Improved 奥秘混进来。
   */
  ids?: readonly string[];
}

/** 手写补充规则（对局内集合 / token 固定集），与生成表合并成 GENPOOL_RULES。 */
export const MANUAL_GENPOOL: Record<string, GenPoolFilter> = {
  // 已亡集合：非 Discover 的复活/召唤查询（HSJSON 2026-08 核实）。
  AV_207: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Xyrella, the Devout
  BAR_334: { source: 'died', anyClass: true, mechanic: 'FRENZY', type: 'MINION' }, // Overlord Saurfang
  DED_008: {
    source: 'died',
    anyClass: true,
    lastDied: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
  }, // Monstrous Parrot
  DMF_002: { source: 'died', anyClass: true, hasRace: true, type: 'MINION' }, // N'Zoth, God of the Deep
  DAL_721: { source: 'died', anyClass: true, race: 'UNDEAD', type: 'MINION' }, // Catrina Muerte
  DED_512: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Amulet of Undying
  DMF_084: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Jewel of N'Zoth
  EDR_238: { source: 'died', anyClass: true, minCost: 8, type: 'MINION' }, // Merithra
  EDR_491: {
    source: 'died',
    anyClass: true,
    diedThisTurn: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
  }, // Archdruid of Thorns
  EDR_891: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', maxCost: 4, type: 'MINION' }, // Ravenous Felhunter
  EDR_892: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', minCost: 5, type: 'MINION' }, // Ferocious Felbat
  ETC_208: { source: 'died', anyClass: true, race: 'BEAST', minCost: 5, type: 'MINION' }, // Stranglethorn Heart
  ETC_428: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Boneshredder
  EX1_190: { source: 'died', anyClass: true, diedThisTurn: true, type: 'MINION' }, // High Inquisitor Whitemane
  FP1_013: { source: 'died', anyClass: true, diedThisTurn: true, type: 'MINION' }, // Kel'Thuzad
  GDB_468: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Wakener of Souls
  CATA_002: { source: 'died', anyClass: true, highestCost: true, type: 'MINION' }, // Calia Menethil
  ICC_831: { source: 'died', anyClass: true, race: 'DEMON', type: 'MINION' }, // Bloodreaver Gul'dan
  JAIL_940: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Undeath Sentence
  LOOT_187: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Twilight's Call
  MAW_012: { source: 'died', anyClass: true, race: 'DEMON', type: 'MINION' }, // All Fel Breaks Loose
  MAW_012t: { source: 'died', anyClass: true, race: 'DEMON', type: 'MINION' }, // All Fel Breaks Loose Infused
  BT_309t: { source: 'died', anyClass: true, race: 'DEMON', type: 'MINION' }, // Kanrethad Prime
  MEND_805: { source: 'died', anyClass: true, diedThisTurn: true, type: 'MINION' }, // Charity
  RLK_531: { source: 'died', anyClass: true, race: 'UNDEAD', type: 'MINION' }, // Infantry Reanimator
  RLK_652: { source: 'died', anyClass: true, maxCost: 2, type: 'MINION' }, // Unending Swarm
  RLK_812: { source: 'died', anyClass: true, maxCost: 3, type: 'MINION' }, // Animate Dead
  RLK_813: { source: 'died', anyClass: true, race: 'UNDEAD', type: 'MINION' }, // Bonecaller
  RLK_832: {
    source: 'died',
    anyClass: true,
    diedAfterMyLastTurn: true,
    race: 'UNDEAD',
    type: 'MINION',
  }, // High Cultist Basaleph
  SCH_162: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Vectus
  TLC_106: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Endbringer Umbra
  TIME_616: { source: 'died', anyClass: true, highestCost: true, race: 'UNDEAD', type: 'MINION' }, // Memoriam Manifest
  TLC_818: {
    source: 'died',
    anyClass: true,
    any: [
      { cost: 1, type: 'MINION' },
      { cost: 2, type: 'MINION' },
      { cost: 3, type: 'MINION' },
    ],
  }, // Resuscitate
  TOY_383: { source: 'died', anyClass: true, type: 'MINION' }, // Raza the Resealed
  TOY_607: { source: 'died', anyClass: true, race: 'MECHANICAL', minCost: 5, type: 'MINION' }, // Inventor Boom
  TOY_886: { source: 'died', anyClass: true, lastDied: true, race: 'DEMON', type: 'MINION' }, // Endgame
  TRL_537: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Da Undatakah
  TRL_566: { source: 'died', anyClass: true, diedThisTurn: true, race: 'BEAST', type: 'MINION' }, // Revenge of the Wild
  VAC_457: {
    branches: [
      {
        label: 'mine',
        filter: { source: 'died', anyClass: true, highestCost: true, type: 'MINION' },
      },
      {
        label: 'opp',
        filter: { source: 'oppDied', anyClass: true, highestCost: true, type: 'MINION' },
      },
    ],
  }, // Rest in Peace
  VAC_948: {
    source: 'died',
    anyClass: true,
    highestDistinct: 3,
    mechanic: 'TAUNT',
    type: 'MINION',
  }, // Hydration Station
  YOP_009: {
    source: 'died',
    anyClass: true,
    any: [
      { cost: 1, type: 'MINION' },
      { cost: 2, type: 'MINION' },
      { cost: 3, type: 'MINION' },
    ],
  }, // Rally!
  // Beaststalker Tavish：Discover and cast 2 Improved Secrets。仅 AV_113t*（HSJSON 无 t4–t6）。
  AV_113: {
    anyClass: true,
    ids: ['AV_113t1', 'AV_113t2', 'AV_113t3', 'AV_113t7', 'AV_113t8', 'AV_113t9'],
  },
  MAW_002: { source: 'died', anyClass: true, type: 'MINION' }, // Habeas Corpses
  SW_310: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Counterfeit Blade
  TTN_855t: { source: 'died', classOnly: true, type: 'MINION' }, // Tyr's Tears
  CATA_560: { source: 'played', anyClass: true, cost: 1 }, // Confront the Tol'vir
  ETC_532: { source: 'played', anyClass: true, type: 'SPELL' }, // Rewind
  MIS_102: { source: 'played', anyClass: true, mechanic: 'DEATHRATTLE' }, // Return Policy
  SW_044: { source: 'played', anyClass: true, type: 'SPELL', spellSchool: 'FEL' }, // Jace Darkweaver
  TIME_103: { source: 'played', anyClass: true, excludeSelf: false }, // Chromie
  TOY_960: {
    source: 'played',
    anyClass: true,
    type: 'MINION',
    any: [{ attack: 1 }, { health: 1 }],
  }, // Joymancer Jepetto
  TRL_065: { source: 'played', anyClass: true, type: 'SPELL' }, // Zul'jin
  VAC_961: { source: 'played', anyClass: true, lastPlayed: true, cost: 1 }, // Pet Parrot
  DED_515: {
    source: 'played',
    anyClass: true,
    lastPlayed: true,
    type: 'SPELL',
    minCost: 6,
  }, // Grey Sage Parrot
  GDB_461: {
    source: 'played',
    anyClass: true,
    lastPlayed: true,
    type: 'MINION',
    race: 'DRAENEI',
  }, // Astral Vigilant
  BOT_434: { source: 'played', anyClass: true, lastPlayed: true, type: 'MINION' }, // Flobbidinous Floop
  CS3_005: { source: 'oppPlayed', anyClass: true, lastPlayed: true }, // Vanessa VanCleef
  TTN_859: { source: 'oppPlayed', anyClass: true, lastPlayed: true }, // Fate Splitter
  RLK_608: { source: 'oppPlayed', anyClass: true, lastPlayed: true, type: 'SPELL' }, // Asvedon
  DINO_407: { source: 'oppPlayed', anyClass: true, lastPlayed: true, type: 'MINION' }, // Mirrex
  TTN_857: {
    branches: [
      { label: 'atk2', filter: { source: 'died', classOnly: true, type: 'MINION', attack: 2 } },
      { label: 'atk3', filter: { source: 'died', classOnly: true, type: 'MINION', attack: 3 } },
      { label: 'atk4', filter: { source: 'died', classOnly: true, type: 'MINION', attack: 4 } },
    ],
  }, // Tyr
  TRL_247: { source: 'discarded', anyClass: true }, // Soulwarden
  UNG_830: { source: 'discarded', anyClass: true, type: 'MINION' }, // Cruel Dinomancer
  GIL_820: { source: 'played', anyClass: true, mechanic: 'BATTLECRY', type: 'MINION' }, // Shudderwock
  GDB_131: { source: 'played', anyClass: true, race: 'DRAENEI' }, // Velen, Leader of the Exiled
  TOY_378: { source: 'played', anyClass: true, type: 'SPELL' }, // The Galactic Projection Orb
  AV_200: { source: 'played', anyClass: true, type: 'SPELL' }, // Magister Dawngrasp
  DAL_558: { source: 'played', anyClass: true, playedThisTurn: true, type: 'SPELL' }, // Archmage Vargoth
  TLC_430: {
    source: 'played',
    anyClass: true,
    playedThisTurn: true,
    type: 'SPELL',
    spellSchool: 'HOLY',
  }, // Creature of the Sacred Cave
  JAIL_500: { source: 'played', anyClass: true, playedThisTurn: true }, // Slice and Dice
  SW_115: {
    source: 'played',
    anyClass: true,
    firstPlayed: true,
    playedThisTurn: true,
    mechanic: 'BATTLECRY',
    type: 'MINION',
  }, // Bolner Hammerbeak
  VAC_415: { source: 'played', anyClass: true, playedLastTurn: true, excludeSelf: false }, // Sasquawk
  WW_053: { source: 'oppPlayed', anyClass: true, playedLastTurn: true, excludeSelf: false }, // Tram Heist
  REV_311: {
    branches: [
      { label: 'minion', filter: { source: 'deck', type: 'MINION' } },
      { label: 'spell', filter: { source: 'deck', type: 'SPELL' } },
    ],
  }, // Nightshade Bud
  REV_948: { source: 'deck', classOnly: true }, // Service Bell
  SW_045: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Auctioneer Jaxon
  GDB_451: { source: 'deck', type: 'SPELL' }, // Triangulate
  TLC_451: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Cursed Catacombs
  NX2_026: { source: 'deck', type: 'MINION', race: 'DEMON' }, // Felscale Evoker
  CFM_605: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Drakonid Operative
  EX1_339: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Thoughtsteal
  ICC_207: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Devour Mind
  OG_335: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Shifting Shade
  UNG_032: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Crystalline Oracle
  RLK_845: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Mind Eater
  GDB_129: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Doommaiden
  TRL_527: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Drakkari Trickster
  EX1_345: { source: 'oppDeck', type: 'MINION', excludeSelf: false }, // Mindgames
  DAL_058: { source: 'oppDeck', type: 'MINION', excludeSelf: false }, // Hecklebot
  FP1_009: { source: 'oppDeck', type: 'MINION', excludeSelf: false }, // Deathlord
  LOOT_353: { source: 'oppDeck', type: 'SPELL', excludeSelf: false }, // Psionic Probe
  BAR_312: { source: 'oppDeck', type: 'SPELL', excludeSelf: false }, // Soothsayer's Caravan
  BRM_030: { source: 'oppClass', classOnly: true, type: 'SPELL' }, // Nefarian
  TIME_432: {
    branches: [
      {
        label: 'mine',
        filter: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false },
      },
      {
        label: 'opp',
        filter: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false },
      },
    ],
  }, // Intertwined Fate
  REV_901: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'], excludeSelf: false }, // Dispossessed Soul
  BAR_325: {
    source: 'hand',
    anyClass: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
    maxCost: 3,
  }, // Razorboar
  BAR_326: {
    source: 'hand',
    anyClass: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
    maxCost: 4,
  }, // Razorfen Beastmaster
  BOT_069: { source: 'hand', anyClass: true, type: 'MINION' }, // The Boomship
  BOT_099: { source: 'hand', anyClass: true, type: 'MINION' }, // Eureka!
  BT_214: { source: 'hand', anyClass: true, race: 'BEAST', type: 'MINION' }, // Beastmaster Leoroxx
  CFM_750: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Krul the Unshackled
  WON_324: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Krul reprint
  DAL_376: { source: 'hand', anyClass: true, race: 'MECHANICAL', type: 'MINION' }, // Oblivitron
  GIL_805: { source: 'hand', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Coffin Crasher
  LOOT_412: { source: 'hand', anyClass: true, type: 'MINION' }, // Kobold Illusionist
  LOOT_420: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Skull of the Man'ari
  TRL_542: { source: 'hand', anyClass: true, race: 'BEAST', type: 'MINION' }, // Oondasta
  UNG_086: { source: 'hand', anyClass: true, type: 'MINION', minAttack: 5 }, // Giant Anaconda
  SW_109: { source: 'hand', anyClass: true, type: 'SPELL', highestCost: true }, // Clumsy Courier
  AV_286: {
    source: 'hand',
    anyClass: true,
    type: 'SPELL',
    spellSchool: 'FEL',
    highestCost: true,
  }, // Felwalker
  EDR_259: { source: 'hand', anyClass: true, type: 'SPELL', highestCost: true }, // Ursol
  ETC_838: { source: 'hand', anyClass: true, race: 'BEAST', type: 'MINION', highestCost: true }, // Big Dreams
  TOY_602: { source: 'hand', anyClass: true, type: 'MINION', highestCost: true }, // Chemical Spill
  SCH_181: {
    any: [
      { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' },
      { source: 'deck', type: 'MINION', race: 'DEMON' },
    ],
  }, // Archwitch Willow
  FP1_022: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Voidcaller
  OG_317: { source: 'hand', anyClass: true, race: 'DRAGON', type: 'MINION' }, // Deathwing, Dragonlord
  ETC_329: { source: 'hand', anyClass: true, type: 'MINION' }, // Kangor, Dancing King
  REV_370: { source: 'hand', anyClass: true, type: 'MINION' }, // Party Crasher
  TIME_850: {
    source: 'hand',
    anyClass: true,
    ids: ['TIME_850', 'TIME_850t', 'TIME_850t1'],
  }, // Lo'Gosh, Blood Fighter
  TIME_850t: {
    source: 'hand',
    anyClass: true,
    ids: ['TIME_850', 'TIME_850t', 'TIME_850t1'],
  }, // Broll, Blood Fighter
  TIME_850t1: {
    source: 'hand',
    anyClass: true,
    ids: ['TIME_850', 'TIME_850t', 'TIME_850t1'],
  }, // Valeera, Blood Fighter
};

export const GENPOOL_RULES: Record<string, GenPoolFilter> = {
  ...GENERATED_GENPOOL,
  ...MANUAL_GENPOOL,
};

/** 规则表登记（C-12）：生成表的核对日期由 build-genpool.mjs 写入。 */
export const GENPOOL_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'GENERATED_GENPOOL',
    'HSJSON enUS cards.collectible.json via scripts/build-genpool.mjs',
    GENERATED_GENPOOL_VERIFIED,
    Object.keys(GENERATED_GENPOOL),
  ),
  ruleTable('MANUAL_GENPOOL', 'HSJSON enUS cards.json', '2026-09-09', Object.keys(MANUAL_GENPOOL)),
];

export function genPoolBaseId(cardId: string): string {
  return stripSetPrefix(cardId);
}

export function genPoolOf(cardId: string): GenPoolFilter | undefined {
  return GENPOOL_RULES[genPoolBaseId(cardId)];
}

export function genPoolNeedsKlass(filter: GenPoolFilter): boolean {
  if (filter.branches && filter.branches.length > 0) {
    return filter.branches.some((b) => genPoolNeedsKlass(b.filter));
  }
  if (filter.any && filter.any.length > 0) {
    return filter.any.some((sub) => genPoolNeedsKlass({ ...filter, any: undefined, ...sub }));
  }
  if (filter.ids && filter.ids.length > 0) return false;
  if (filter.excludePlayerClass || filter.classOnly) return true;
  if (filter.source && filter.source !== 'collectible') return false;
  return !filter.anyClass && !(filter.poolClasses && filter.poolClasses.length > 0);
}

/** cardMatchesGenPool 看到的卡字段（CardsDb 卡的子集） */
export type GenPoolCard = {
  id?: string;
  type?: string;
  mechanics?: string[];
  races?: string[];
  spellSchool?: string;
  rarity?: string;
  cost: number;
  attack?: number;
  health?: number;
  cardClass?: string;
  classes?: string[];
};

/**
 * 形态匹配：类型 / 机制 / 种族 / 学派 / 稀有度 / 费用 / 攻血 / 精确 id，不看职业。
 * 对局内集合（牌库 / 手牌 / 墓地 …）只用这一半（trackerRelated.zoneMatchesGenPool）。
 */
export function cardMatchesGenPoolShape(card: GenPoolCard, filter: GenPoolFilter): boolean {
  if (filter.ids && filter.ids.length > 0) {
    const id = card.id ? stripSetPrefix(card.id) : '';
    if (!id || !filter.ids.some((x) => stripSetPrefix(x) === id)) return false;
  }
  if (filter.any && filter.any.length > 0) {
    return filter.any.some((sub) =>
      cardMatchesGenPoolShape(card, { ...filter, any: undefined, ...sub }),
    );
  }
  if (filter.type && card.type !== filter.type) return false;
  if (filter.types && filter.types.length > 0 && !filter.types.includes(card.type ?? ''))
    return false;
  if (filter.mechanic && !(card.mechanics ?? []).includes(filter.mechanic)) return false;
  if (filter.race && !(card.races ?? []).includes(filter.race)) return false;
  if (filter.hasRace && !(card.races && card.races.length > 0)) return false;
  if (filter.spellSchool && card.spellSchool !== filter.spellSchool) return false;
  if (filter.rarity && card.rarity !== filter.rarity) return false;
  if (filter.cost != null && card.cost !== filter.cost) return false;
  if (filter.minCost != null && card.cost < filter.minCost) return false;
  if (filter.maxCost != null && card.cost > filter.maxCost) return false;
  if (filter.attack != null && card.attack !== filter.attack) return false;
  if (filter.minAttack != null && (card.attack ?? 0) < filter.minAttack) return false;
  if (filter.health != null && card.health !== filter.health) return false;
  return true;
}

/**
 * 职业匹配：poolClasses > excludePlayerClass > anyClass > 玩家职业 + 中立（classOnly 不含中立）。
 * 多职业卡只属于 classes 明列职业；即使兼容字段写成 NEUTRAL 也不能泄漏给其它职业。
 */
export function cardMatchesGenPoolClass(
  card: Pick<GenPoolCard, 'cardClass' | 'classes'>,
  filter: GenPoolFilter,
  klass?: string,
): boolean {
  const classes = (card.classes ?? []).filter(Boolean);
  if (filter.poolClasses && filter.poolClasses.length > 0) {
    const allowed = filter.poolClasses;
    if (classes.length > 0) return classes.some((c) => allowed.includes(c));
    return !!card.cardClass && allowed.includes(card.cardClass);
  }
  if (filter.excludePlayerClass) {
    if (!klass) return false;
    if (classes.length > 0) return classes.every((c) => c !== klass && c !== 'NEUTRAL');
    const cc = card.cardClass;
    return !!cc && cc !== 'NEUTRAL' && cc !== klass;
  }
  if (filter.anyClass) return true;
  if (!klass) return false;
  if (classes.length > 0) return classes.includes(klass);
  const cc = card.cardClass;
  if (!cc) return false;
  if (filter.classOnly) return cc === klass;
  return cc === 'NEUTRAL' || cc === klass;
}

export function cardMatchesGenPool(
  card: GenPoolCard,
  filter: GenPoolFilter,
  klass?: string,
): boolean {
  if (filter.any && filter.any.length > 0) {
    // any 子池各自带职业约束（如 SCH_181 手牌 anyClass + 牌库本职业），逐子池整体判定
    return filter.any.some((sub) =>
      cardMatchesGenPool(card, { ...filter, any: undefined, ...sub }, klass),
    );
  }
  return cardMatchesGenPoolShape(card, filter) && cardMatchesGenPoolClass(card, filter, klass);
}
