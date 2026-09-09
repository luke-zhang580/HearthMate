/**
 * 墓地机制池规则表：卡牌 id → 结算时查阅的池类型。
 * id 不含 CORE_/VAN_ 前缀（查询时归一化）。
 *
 * 白名单覆盖「查询墓地的牌」（复活术/恩佐斯/任何鳍等），不是池内成员本身。
 * 未知新卡用名称启发式兜底（恩佐斯 / Anyfin / 明确复活法术名），
 * 宁可漏匹配也不把「复生」随从算进复活查询。
 *
 * 表级不变量（C-01）：已在 GENPOOL_RULES / DRAW_POOL_RULES 里有声明式规则的 id
 * 永不走名称兜底——DMF_002「恩佐斯，深海之神」要弹「各种族一只」的生成池，
 * 不是恩佐斯正则命中的亡语池；WON_057 玛瑙主教复刻同理。名称兜底也只对
 * 随从 / 法术生效，英雄皮肤 HERO_07at「恩佐斯，最后的手段」不查墓地。
 */
import { stripSetPrefix } from '../../shared/cardId.js';
import { GENPOOL_RULES } from './outFinder';
import { ruleTable, type RuleTable } from './ruleMeta';

export type PoolKind = 'resurrect' | 'deathrattle' | 'murloc' | 'mech' | 'taunt';

export const POOL_RULES: Record<string, PoolKind> = {
  // —— 复活池（友方已阵亡随从）——
  BRM_017: 'resurrect', // 复活
  DAL_724: 'resurrect', // 群体复活
  ICC_213: 'resurrect', // 永恒服役
  KAR_204: 'resurrect', // 玛瑙主教
  LOOT_507: 'resurrect', // 次级钻石法术宝石
  BOT_912: 'mech', // 康戈尔的无尽大军：仅机械
  ICC_835: 'taunt', // 哈多诺克斯：仅嘲讽随从
  SCH_514: 'resurrect', // Raise Dead / 亡灵接引人
  ULD_268: 'resurrect', // 接魂者 Psychopomp
  LOOT_507t: 'resurrect', // Diamond Spellstone
  LOOT_507t2: 'resurrect', // Greater Diamond Spellstone

  // —— 亡语池（友方已阵亡且带亡语的随从）——
  OG_133: 'deathrattle', // 恩佐斯，腐蚀者
  DAL_377: 'deathrattle', // 九命
  // Da Undatakah 是 TRL_537，已走 GENPOOL_RULES；TRL_514 是 Belligerent Gnome，不得入表

  // —— 鱼人池（友方已阵亡的鱼人）——
  LOE_026: 'murloc', // 任何鳍都可能发生
};

// 只匹配恩佐斯本体（名字以「恩佐斯，」/"N'Zoth,"开头），不误伤「恩佐斯的xx」衍生随从
const NZOTH = /^恩佐斯[，,]|^n['’]zoth,/i;
const ANYFIN = /任何鳍|anyfin/i;
/** 明确的复活查询法术名，避免「复生」随从误入 */
const RESURRECT_NAME = /复活术|群体复活|永恒服役|玛瑙主教|^复活$|^resurrect$|mass resurrection/i;

/** 名称兜底只对这两类查询卡生效；类型未知（卡库缺卡）时仍允许兜底。 */
const NAME_FALLBACK_TYPES: ReadonlySet<string> = new Set(['MINION', 'SPELL']);

/** 该 id 是否已有声明式池规则（生成池 / 抽牌池）——有则名称兜底让位。 */
export function hasDeclaredPoolRule(cardId: string): boolean {
  const base = normalizePoolId(cardId);
  return base in GENPOOL_RULES || base in DRAW_POOL_RULES;
}

/**
 * 查询卡 → 墓地池种类；先查白名单，再按名称兜底。
 * 名称兜底的前提：无声明式规则（见文件头不变量）且 type 是随从 / 法术（或未知）。
 */
export function poolKindOf(cardId: string, name?: string, type?: string): PoolKind | undefined {
  const base = normalizePoolId(cardId);
  if (POOL_RULES[base]) return POOL_RULES[base];
  if (hasDeclaredPoolRule(base)) return undefined;
  if (type && !NAME_FALLBACK_TYPES.has(type.toUpperCase())) return undefined;
  const n = name ?? '';
  if (NZOTH.test(n)) return 'deathrattle';
  if (ANYFIN.test(n)) return 'murloc';
  if (RESURRECT_NAME.test(n)) return 'resurrect';
  return undefined;
}

/**
 * @deprecated 直接从 `shared/cardId.js` 导入；此处二次导出只为兼容
 * archetypes / cloudParse / firestonePack / arenaPickScore / trackerCs 的旧 import（C-23）。
 */
export { stripSetPrefix };

function normalizePoolId(cardId: string): string {
  return stripSetPrefix(cardId);
}

/**
 * 已知抽牌池：从剩余牌库抽取「确定集合」的查询卡。
 * 不含发现/生成；无名称启发式。id 不含 CORE_/VAN_（查询时归一化）。
 */
export interface DrawPoolFilter {
  type?: 'MINION' | 'SPELL' | 'WEAPON';
  mechanic?: string;
  race?: string;
  cost?: number;
  minCost?: number;
  maxCost?: number;
  /** 牌库 attack 精确匹配（如 Crystology 抽 1 攻、Holy Eggbearer 抽 0 攻） */
  attack?: number;
  /** 牌库 health 精确匹配（如 Salhet's Pride 抽 1 血随从） */
  health?: number;
  /** 至少有一个随从种族（不同类型各抽一只的候选并集） */
  hasRace?: boolean;
  /** 法术学派精确匹配（如 Herald of Lokholar 抽冰霜法术） */
  spellSchool?: string;
  /** 名称前缀（如 Libram of …）；大小写不敏感 */
  namePrefix?: string;
  /** OR 子池（如 Countess 的突袭/吸血/亡语） */
  any?: readonly DrawPoolFilter[];
}

export const DRAW_POOL_RULES: Record<string, DrawPoolFilter> = {
  LOOT_211: { type: 'MINION' }, // Elven Minstrel：Combo 抽 2 张随从
  UNG_020: { mechanic: 'SECRET' }, // Arcanologist：抽一张奥秘
  GIL_581: { type: 'MINION', race: 'ELEMENTAL' }, // Sandbinder：抽一张元素
  ICC_801: { type: 'MINION', mechanic: 'DIVINE_SHIELD' }, // Howling Commander：抽一张圣盾随从
  UNG_913: { type: 'MINION', cost: 1 }, // Tol'vir Warden：抽两张 1 费随从
  BOT_909: { type: 'MINION', attack: 1 }, // Crystology：抽两张 1 攻随从
  DINO_411: { type: 'MINION', attack: 0 }, // Holy Eggbearer：抽一张 0 攻随从
  EX1_317: { type: 'MINION', race: 'DEMON' }, // Sense Demons：从牌库抽两张恶魔
  CFM_905: { type: 'MINION', cost: 1 }, // Small-Time Recruits：从牌库抽三张 1 费随从
  ICC_089: { type: 'MINION', race: 'MURLOC' }, // Ice Fishing：从牌库抽两张鱼人
  NEW1_016: { type: 'MINION', race: 'PIRATE' }, // Captain's Parrot：从牌库抽一张海盗
  ULD_726: { mechanic: 'SECRET' }, // Ancient Mysteries：从牌库抽一张奥秘
  TRL_244: { type: 'MINION', race: 'BEAST' }, // Predatory Instincts：从牌库抽一张野兽
  DAL_604: { type: 'MINION', race: 'MECHANICAL' }, // Ursatron：亡语从牌库抽一张机械
  ICC_415: { type: 'MINION' }, // Stitched Tracker：发现一张牌库里随从的复制
  BOT_291: { type: 'SPELL', minCost: 5 }, // Storm Chaser：从牌库抽一张 5 费或以上法术
  BOT_509: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // Dead Ringer：亡语抽一张亡语随从
  DRG_031: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // Necrium Apothecary：连击抽一张亡语随从
  DRG_010: { type: 'MINION', mechanic: 'RUSH' }, // Diving Gryphon：抽一张突袭随从
  GIL_580: { type: 'MINION', mechanic: 'RUSH' }, // Town Crier：抽一张突袭随从
  TRL_329: { type: 'MINION', mechanic: 'RUSH' }, // Akali, the Rhino：超杀抽一张突袭随从
  DRG_025: { type: 'MINION', race: 'PIRATE' }, // Ancharrr：英雄攻击后抽一张海盗
  TRL_124: { type: 'MINION', race: 'PIRATE' }, // Raiding Party：抽两张海盗
  DAL_752: { type: 'MINION' }, // Jepetto Joybuzz：抽两张随从
  GIL_807: { type: 'MINION' }, // Bogshaper：施法后抽一张随从
  ICC_281: { type: 'WEAPON' }, // Forge of Souls：抽两张武器
  LOOT_033: { type: 'WEAPON' }, // Cavern Shinyfinder：抽一张武器
  SCH_422: { mechanic: 'OUTCAST' }, // Double Jump：抽一张流放牌
  GIL_557: { mechanic: 'COMBO' }, // Cursed Castaway：亡语抽一张连击牌
  BOT_573: { mechanic: 'SECRET' }, // Subject 9：抽 5 张不同奥秘
  DAL_372: { type: 'SPELL' }, // Arcane Fletcher：打出 1 费随从后抽一张法术
  DRG_324: { type: 'SPELL' }, // Elemental Allies：奖励从牌库抽三张法术
  TRL_260: { type: 'MINION', cost: 1 }, // Bwonsamdi, the Dead：抽 1 费随从直到手满
  TRL_520: { type: 'MINION', race: 'MURLOC' }, // Murloc Tastyfin：亡语抽两张鱼人
  ULD_438: { type: 'MINION', health: 1 }, // Salhet's Pride：亡语抽两张 1 血随从
  // —— 2026-08 HSJSON 扩表：确定集合、不改所抽牌费用、不看牌序 ——
  BOT_242: {}, // Myra's Unstable Element：抽剩余牌库
  AV_147: { mechanic: 'SECRET' }, // Dun Baldar Bunker
  JAM_001: { mechanic: 'SECRET' }, // Costumed Singer
  AV_213: { type: 'MINION' }, // Vitality Surge
  BAR_876: { type: 'MINION' }, // Northwatch Commander
  CATA_820: { type: 'MINION' }, // Supply Run
  DMF_069: { type: 'MINION' }, // Claw Machine
  ONY_017: { type: 'MINION' }, // Horn of Wrathion
  RLK_553: { type: 'MINION' }, // Prescience
  SW_315: { type: 'MINION' }, // Alliance Bannerman
  TIME_003: { type: 'MINION' }, // Portal Vanguard
  TIME_037: { type: 'MINION' }, // Disciple of the Dove
  TIME_750: { type: 'MINION' }, // Precursory Strike
  TLC_231: { type: 'MINION' }, // Story of Barnabus
  TOY_352: { type: 'MINION' }, // Fetch!
  TOY_510: { type: 'MINION' }, // Dig for Treasure
  TOY_703: { type: 'MINION' }, // Colifero the Artist
  WC_016: { type: 'MINION' }, // Shroud of Concealment
  WORK_050: { type: 'MINION' }, // Un'Goro Brochure
  WW_811: { type: 'MINION' }, // Ten Gallon Hat
  JAIL_866: { type: 'MINION' }, // Lethal Recipe
  GDB_137: { type: 'MINION' }, // Libram of Clarity
  AV_281: { type: 'SPELL' }, // Felfire in the Hole!
  AV_284: { type: 'SPELL' }, // Balinda Stonehearth
  BT_014: { type: 'SPELL' }, // Starscryer
  CS3_034: { type: 'SPELL' }, // Malygos the Spellweaver
  LEG_CS3_034: { type: 'SPELL' }, // Malygos the Spellweaver (legacy id)
  DED_505: { type: 'SPELL' }, // Hullbreaker
  DED_516: { type: 'SPELL' }, // Deepwater Evoker
  GDB_310: { type: 'SPELL' }, // Ethereal Oracle
  RLK_224: { type: 'SPELL' }, // Overseer Frigidara
  LEG_RLK_224: { type: 'SPELL' }, // Overseer Frigidara (legacy id)
  SW_111: { type: 'SPELL' }, // Sanctum Chandler
  SW_450: { type: 'SPELL' }, // Sorcerer's Gambit
  WC_005: { type: 'SPELL' }, // Primal Dungeoneer
  WC_805: { type: 'SPELL' }, // Frostweave Dungeoneer
  WW_327: { type: 'SPELL' }, // Cactus Cutter
  VAC_437: { type: 'SPELL' }, // Buttons
  AV_565: { type: 'WEAPON' }, // Axe Berserker
  BT_124: { type: 'WEAPON' }, // Corsair Cache
  DMF_704: { type: 'WEAPON' }, // Cagematch Custodian
  ETC_418: { type: 'WEAPON' }, // Instrument Tech
  MAW_029: { type: 'WEAPON' }, // Weapons Expert
  SW_028: { type: 'WEAPON' }, // Raid the Docks
  BAR_043: { type: 'MINION', race: 'MURLOC' }, // Tinyfin's Caravan
  TSC_034: { type: 'MINION', race: 'MURLOC' }, // Gorloc Ravager
  DMF_194: { type: 'MINION', race: 'DRAGON' }, // Redscale Dragontamer
  WW_816: { type: 'MINION', race: 'DRAGON' }, // Take to the Skies
  BT_213: { type: 'MINION', race: 'BEAST' }, // Scavenger's Ingenuity
  SW_457: { type: 'MINION', race: 'BEAST' }, // Leatherworking Kit
  WW_807: { type: 'MINION', race: 'BEAST' }, // Messenger Buzzard
  GDB_463: { type: 'MINION', race: 'DRAENEI' }, // Troubled Mechanic
  SW_029: { type: 'MINION', race: 'PIRATE' }, // Harbor Scamp
  TSC_085: { type: 'MINION', race: 'PIRATE' }, // Cutlass Courier
  TOY_524: { type: 'MINION', race: 'DEMON' }, // Game Master Nemsy
  TSC_826: { type: 'MINION', race: 'NAGA' }, // Crushclaw Enforcer
  BAR_328: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // Vengeful Spirit
  BAR_330: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // Tuskpiercer
  REV_310: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // Death Blossom Whomper
  CFM_752: { type: 'MINION', mechanic: 'TAUNT' }, // Stolen Goods
  WON_110: { type: 'MINION', mechanic: 'TAUNT' }, // Stolen Goods reprint
  RLK_601: { type: 'MINION', mechanic: 'TAUNT' }, // Last Stand
  TOY_605: { type: 'MINION', mechanic: 'TAUNT' }, // Quality Assurance
  DMF_526: { type: 'MINION', mechanic: 'RUSH' }, // Stage Dive
  TOY_517: { type: 'MINION', mechanic: 'RUSH' }, // Plucky Paintfin
  WW_408: { mechanic: 'OUTCAST' }, // Bartend-O-Bot
  EDR_485: { type: 'MINION', minCost: 7 }, // Rotheart Dryad
  EDR_571: { type: 'SPELL', minCost: 5 }, // Fae Trickster
  TLC_432: { type: 'MINION', mechanic: 'DEATHRATTLE', maxCost: 3 }, // Dread Raptor
  SW_405: { mechanic: 'DEATHRATTLE', maxCost: 4 }, // Sketchy Information
  VAC_528: { type: 'MINION', hasRace: true }, // All You Can Eat
  TLC_222: { type: 'MINION', hasRace: true }, // Flight of the Firehawk
  GIL_578: {
    any: [{ mechanic: 'RUSH' }, { mechanic: 'LIFESTEAL' }, { mechanic: 'DEATHRATTLE' }],
  }, // Countess Ashmore
  KAR_061: {
    any: [
      { type: 'MINION', race: 'BEAST' },
      { type: 'MINION', race: 'DRAGON' },
      { type: 'MINION', race: 'MURLOC' },
    ],
  }, // The Curator
  DMF_525: {
    any: [
      { type: 'MINION', race: 'MECHANICAL' },
      { type: 'MINION', race: 'DRAGON' },
      { type: 'MINION', race: 'PIRATE' },
    ],
  }, // Ringmaster Whatley
  SW_081: {
    any: [
      { type: 'MINION', mechanic: 'RUSH' },
      { type: 'MINION', mechanic: 'TAUNT' },
      { type: 'MINION', mechanic: 'DIVINE_SHIELD' },
    ],
  }, // Varian, King of Stormwind
  ETC_026: {
    any: [{ type: 'SPELL' }, { type: 'MINION' }, { type: 'WEAPON' }],
  }, // Guitar Soloist
  WON_092h: {
    any: [
      { type: 'MINION', mechanic: 'CHARGE' },
      { type: 'MINION', mechanic: 'DIVINE_SHIELD' },
      { type: 'MINION', mechanic: 'TAUNT' },
      { type: 'MINION', mechanic: 'WINDFURY' },
    ],
  }, // Al'Akir, the Winds of Time
  EDR_843: { any: [{ type: 'SPELL' }, { type: 'MINION' }] }, // Reforestation
  AV_328: {
    any: [
      { type: 'SPELL', spellSchool: 'HOLY' },
      { type: 'SPELL', spellSchool: 'SHADOW' },
    ],
  }, // Spirit Guide：亡语抽神圣+暗影法术（并集，口径同 Countess Ashmore）
  TSC_072: {
    any: [{ type: 'MINION', race: 'NAGA' }, { type: 'SPELL' }],
  }, // Conch's Call：抽纳迦+法术
  BAR_551: {
    any: [
      { type: 'SPELL', cost: 1 },
      { type: 'SPELL', cost: 2 },
      { type: 'SPELL', cost: 3 },
    ],
  }, // Barak Kodobane：抽 1/2/3 费法术
  TOY_882: {
    any: [
      { type: 'MINION', mechanic: 'DIVINE_SHIELD' },
      { type: 'MINION', mechanic: 'AURA' },
    ],
  }, // Trinket Artist：抽圣盾随从+光环随从
  NX2_023: { type: 'MINION', hasRace: true }, // The Purator：各类型一只的候选并集（同 All You Can Eat）
  // —— 从牌库置入/召唤/施放（确定剩余集合，不是抽后再减费/牌序/相对费用）——
  AT_079: { mechanic: 'SECRET' }, // Mysterious Challenger
  WON_334: { mechanic: 'SECRET' }, // Mysterious Challenger reprint
  ICC_086: { mechanic: 'SECRET' }, // Glacial Mysteries
  FP1_004: { mechanic: 'SECRET' }, // Mad Scientist
  GIL_634: { mechanic: 'SECRET' }, // Bellringer Sentry
  AV_224: { mechanic: 'SECRET' }, // Spring the Trap
  BAR_875: { mechanic: 'SECRET' }, // Sword of the Fallen
  REV_826: { mechanic: 'SECRET' }, // Private Eye
  DMF_079: { mechanic: 'SECRET' }, // Inconspicuous Rider
  DRG_252: { mechanic: 'SECRET' }, // Phase Stalker
  TRL_530: { mechanic: 'SECRET' }, // Masked Contender
  BOT_429: { type: 'MINION' }, // Flark's Boom-Zooka
  BOT_433: { type: 'MINION' }, // Dr. Morrigan
  DED_508: { type: 'MINION' }, // Proving Grounds
  SW_021: { type: 'MINION' }, // Cowardly Grunt
  OG_042: { type: 'MINION' }, // Y'Shaarj, Rage Unbound
  SCH_533: { type: 'MINION' }, // Commencement
  VAC_533: { type: 'MINION' }, // Food Fight
  VAC_926: { type: 'MINION' }, // Cliff Dive
  DMF_089: { type: 'MINION' }, // Maxima Blastenheimer
  DRG_051: { type: 'MINION' }, // Strength in Numbers
  WORK_043: { type: 'MINION' }, // Travelmaster Dungar
  YOD_028: { type: 'MINION', cost: 1 }, // Skydiving Instructor
  BAR_912: { type: 'MINION', cost: 1 }, // Apothecary's Caravan
  ETC_318: { type: 'MINION', cost: 1 }, // Boogie Down
  VAC_960: { type: 'MINION', cost: 1 }, // Trusty Fishing Rod
  JAIL_327: { type: 'MINION', maxCost: 2 }, // Reinforcement Aura
  JAIL_516: { type: 'MINION', maxCost: 2 }, // Scarlet Recruiter
  LOOT_309: { type: 'MINION', maxCost: 4 }, // Oaken Summons
  OG_290: { type: 'MINION', cost: 10 }, // Ancient Harbinger
  AV_290: { type: 'SPELL' }, // Iceblood Tower
  LOOT_414: { type: 'SPELL' }, // Grand Archivist
  SCH_141: { type: 'SPELL' }, // High Abbess Alura
  LOOT_172: { type: 'SPELL' }, // Dragon's Fury
  LOOT_539: { type: 'SPELL' }, // Spiteful Summoner
  TLC_438: { type: 'SPELL', maxCost: 2 }, // Violet Treasuregill
  GIL_537: { type: 'WEAPON' }, // Deadly Arsenal
  WC_029: { type: 'WEAPON' }, // Selfless Sidekick
  VAC_924: { type: 'WEAPON' }, // Weapons Attendant
  BT_486: { type: 'MINION', race: 'DEMON' }, // Pit Commander
  ETC_082: { type: 'MINION', race: 'DEMON' }, // Dirge of Despair
  CFM_344: { type: 'MINION', race: 'MURLOC' }, // Finja, the Flying Star
  ULD_716: { type: 'MINION', race: 'MURLOC' }, // Tip the Scales
  TRL_126: { type: 'MINION', race: 'PIRATE' }, // Captain Hooktusk
  AV_336: { type: 'MINION', race: 'BEAST' }, // Wing Commander Ichman
  ONY_009: { type: 'MINION', race: 'BEAST', maxCost: 5 }, // Pet Collector
  SCH_610: { type: 'MINION', race: 'BEAST', maxCost: 5 }, // Guardian Animals
  BAR_329: { type: 'MINION', mechanic: 'DEATHRATTLE', maxCost: 5 }, // Death Speaker Blackthorn
  TLC_810: { type: 'MINION', mechanic: 'DEATHRATTLE' }, // High Cultist Herenn
  WON_345: { type: 'MINION', mechanic: 'TAUNT' }, // Valstann Staghelm
  TOY_812: {
    any: [
      { type: 'MINION', mechanic: 'DIVINE_SHIELD' },
      { type: 'MINION', mechanic: 'RUSH' },
      { type: 'MINION', mechanic: 'TAUNT' },
    ],
  }, // Pipsi Painthoof
  WW_440: {
    any: [
      { type: 'MINION', race: 'ELEMENTAL' },
      { type: 'MINION', race: 'BEAST' },
    ],
  }, // Thunderbringer
  SCH_305: {}, // Secret Passage
  VAC_444: {}, // Overplanner
  SW_069: {}, // Enthusiastic Banker
  BOT_404: {
    any: [
      { type: 'MINION', cost: 7 },
      { type: 'MINION', cost: 8 },
      { type: 'MINION', cost: 9 },
      { type: 'MINION', cost: 10 },
    ],
  }, // Juicy Psychmelon
  TLC_236: {
    any: [
      { type: 'MINION', cost: 1 },
      { type: 'MINION', cost: 2 },
      { type: 'MINION', cost: 3 },
      { type: 'MINION', cost: 4 },
    ],
  }, // Hybridization
  DAL_059: { type: 'MINION' }, // Dimensional Ripper
  TTN_430: { type: 'MINION' }, // Creation Protocol
  WW_392: { type: 'MINION' }, // Elise, Badlands Savior
  TOY_884: { type: 'MINION', race: 'DEMON' }, // Crane Game
  WON_028: { type: 'MINION', race: 'BEAST', maxCost: 3 }, // Trial of the Jormungars
  CS3_015: { type: 'MINION', race: 'BEAST' }, // Selective Breeder
  LEG_CS3_015: { type: 'MINION', race: 'BEAST' }, // Selective Breeder (legacy id)
  UNG_029: { type: 'SPELL' }, // Shadow Visions
  JAIL_882: { type: 'SPELL' }, // R4T-C4TCH3R
  DMF_516: {}, // Grand Empress Shek'zara
  DAL_173: { type: 'MINION' }, // Darkest Hour：每消灭一只，从牌库随机召唤随从
  TIME_870: { type: 'MINION' }, // Gladiatorial Combat：从牌库随机召唤随从
  DINO_131: { type: 'MINION', race: 'BEAST' }, // Possessed Animancer：亡语从牌库随机召唤野兽
  JAIL_906: { type: 'MINION', race: 'DEMON' }, // Moragg：亡语从牌库随机召唤恶魔
  NX2_026: { type: 'MINION', race: 'DEMON' }, // Felscale Evoker：从牌库召唤另一只恶魔
  // —— 学派/种族/精确费用：确定剩余集合，不含抽后再减费、双池 AND、相对费用 ——
  AV_101: { type: 'SPELL', spellSchool: 'FROST' }, // Herald of Lokholar
  RLK_511: { type: 'SPELL', spellSchool: 'FROST' }, // Harbinger of Winter
  BAR_873: { type: 'SPELL', spellSchool: 'HOLY' }, // Knight of Anointment
  WW_344: { type: 'SPELL', spellSchool: 'HOLY' }, // Hi Ho Silverwing
  FIR_929: { type: 'SPELL', spellSchool: 'FIRE' }, // Living Flame
  TLC_223: { type: 'SPELL', spellSchool: 'FIRE' }, // Volcanic Thrasher
  TID_704: { type: 'SPELL', spellSchool: 'FEL' }, // Fossil Fanatic
  SW_444: { type: 'SPELL', spellSchool: 'SHADOW' }, // Twilight Deceptor
  GVG_015: { type: 'SPELL', spellSchool: 'SHADOW' }, // Darkbomb
  WON_095: { type: 'SPELL', spellSchool: 'SHADOW' }, // Darkbomb reprint
  REV_318: { type: 'SPELL', spellSchool: 'NATURE' }, // Widowbloom Seedsman
  END_003: { type: 'MINION', race: 'UNDEAD' }, // Finality
  EDR_226: { type: 'MINION', race: 'BEAST' }, // Exotic Houndmaster
  NX2_014: { type: 'SPELL', cost: 1 }, // Trinket Tracker
  TOY_391: { type: 'MINION', minCost: 5 }, // Caricature Artist
  TOY_504: { type: 'SPELL', minCost: 5 }, // Hagatha the Fabled
  DED_003: { type: 'SPELL', mechanic: 'CHOOSE_ONE' }, // Jerry Rig Carpenter：抽一张抉择法术
  TSC_702: { type: 'MINION' }, // Switcheroo：抽两张随从
  ETC_364: { type: 'MINION' }, // Chorus Riff：抽一张随从
  DMF_515: { type: 'SPELL' }, // Swindle：抽一张法术（连击另抽随从不并入）
  REV_938: { type: 'SPELL' }, // Door of Shadows：抽一张法术
  SW_095: { mechanic: 'OVERLOAD' }, // Investment Opportunity：抽一张过载牌
  TOY_388: { type: 'MINION' }, // Chalk Artist：抽一张随从
  TTN_951: { mechanic: 'CHOOSE_ONE' }, // Embrace of Nature：抽一张抉择牌
  VAC_431: { type: 'SPELL' }, // Under the Sea：抽一张（其他）法术
  WW_425: { type: 'SPELL', spellSchool: 'ARCANE' }, // Stargazing：抽一张奥术法术
  WW_429: { type: 'MINION', race: 'ELEMENTAL' }, // Mes'Adune：抽一张元素
  WON_090: { mechanic: 'OVERLOAD' }, // Pebbly Page：抽一张过载牌
  ETC_840: { type: 'MINION', race: 'BEAST' }, // Banjosaur：抽一张野兽
  GDB_728: { namePrefix: 'Libram of' }, // Interstellar Researcher：抽一张圣契
};

export function drawPoolOf(cardId: string): DrawPoolFilter | undefined {
  return DRAW_POOL_RULES[normalizePoolId(cardId)];
}

/** 本模块规则表登记（C-12）：查询卡都是随从 / 法术 / 武器 / 英雄牌，池内成员不在表里。 */
export const POOL_RULE_TABLES: readonly RuleTable[] = [
  ruleTable('POOL_RULES', 'HSJSON enUS cards.json', '2026-09-09', Object.keys(POOL_RULES), {
    types: ['MINION', 'SPELL'],
  }),
  ruleTable(
    'DRAW_POOL_RULES',
    'HSJSON enUS cards.json',
    '2026-09-09',
    Object.keys(DRAW_POOL_RULES),
    {
      types: ['MINION', 'SPELL', 'WEAPON', 'HERO', 'LOCATION'],
    },
  ),
];

/** 声明式过滤器能看到的卡字段（CardsDb 卡的子集；deckAffect 同口径） */
export type DrawPoolCard = {
  type?: string;
  mechanics?: string[];
  races?: string[];
  cost: number;
  attack?: number;
  health?: number;
  spellSchool?: string;
  name?: string;
};

export function cardMatchesDrawPool(card: DrawPoolCard, filter: DrawPoolFilter): boolean {
  if (filter.any && filter.any.length > 0) {
    return filter.any.some((sub) =>
      cardMatchesDrawPool(card, { ...filter, any: undefined, ...sub }),
    );
  }
  if (filter.type && card.type !== filter.type) return false;
  if (filter.mechanic && !(card.mechanics ?? []).includes(filter.mechanic)) return false;
  if (filter.race && !(card.races ?? []).includes(filter.race)) return false;
  if (filter.hasRace && !(card.races && card.races.length > 0)) return false;
  if (filter.spellSchool && card.spellSchool !== filter.spellSchool) return false;
  if (
    filter.namePrefix &&
    !(card.name ?? '').toLowerCase().startsWith(filter.namePrefix.toLowerCase())
  )
    return false;
  if (filter.cost != null && card.cost !== filter.cost) return false;
  if (filter.minCost != null && card.cost < filter.minCost) return false;
  if (filter.maxCost != null && card.cost > filter.maxCost) return false;
  if (filter.attack != null && card.attack !== filter.attack) return false;
  if (filter.health != null && card.health !== filter.health) return false;
  return true;
}
