/**
 * 声明式专用计数器：id → Auto/Always/Never（双方独立）。
 * Auto：职业/已观测数值，外加已核实协同卡白名单（卡组或已打出）。
 * 玩家标签名来自 HearthSim GameTag（CORPSES / JADE_GOLEM / INVOKE_COUNTER /
 * CTHUN_ATTACK_BUFF / PLAYED_CTHUN_* 等），不编造。
 * 克苏恩/青玉那串对照 Firestone 18.13.9 counters/impl（cthun、jade-golem、galakrond、
 * pogo、watchpost、libram-played、relic、abyssal-curse、lightray）。
 */

import { stripSetPrefix } from '../../shared/cardId.js';
import {
  SPECIAL_COUNTER_IDS,
  counterVisSelectValue,
  shouldShowCounter,
  type CounterModes,
  type CounterSideModes,
  type CounterVis,
  type SpecialCounterId,
} from '../../shared/counters.js';
import { ruleTable, type RuleTable } from './ruleMeta';
import { loadRuleFile, stringRecord, stringSet } from './ruleData';

export {
  SPECIAL_COUNTER_IDS,
  counterVisSelectValue,
  shouldShowCounter,
  type CounterModes,
  type CounterSideModes,
  type CounterVis,
  type SpecialCounterId,
};

const VIS: ReadonlySet<string> = new Set(['auto', 'always', 'never']);

/**
 * 计数器协同卡白名单全部外置到 data/rules/specialCounters.json（每个新系列都要加卡，
 * 原来写死在本文件里意味着每次扩展都得发版）。读不到时逐表降级为空集——
 * 计数器不显示好过按半份表显示错数。
 */
const COUNTER_FILE = loadRuleFile<{
  src?: string;
  verified?: string;
  tables?: Record<string, string[]>;
  playerCounterTags?: Record<string, string>;
}>('specialCounters.json', 'hearthmate.rules.specialCounters/1');

function counterTable(name: string): ReadonlySet<string> {
  return stringSet(COUNTER_FILE?.tables?.[name]);
}

export function defaultCounterModes(): CounterModes {
  // SPECIAL_COUNTER_IDS 就是 SpecialCounterId 的定义源（shared/counters.ts），循环必然覆盖全部键；
  // Partial 只在循环内出现，返回前的断言由 ruleTables.test 的「键集 = 数组」用例兜底。
  const modes: Partial<CounterModes> = {};
  for (const id of SPECIAL_COUNTER_IDS) {
    modes[id] = { mine: 'auto', opp: 'auto' };
  }
  return modes as CounterModes;
}

export function sanitizeCounterModes(raw: unknown): CounterModes | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const src = raw as Record<string, unknown>;
  const out = defaultCounterModes();
  for (const id of SPECIAL_COUNTER_IDS) {
    const row = src[id];
    if (!row || typeof row !== 'object' || Array.isArray(row)) continue;
    const rec = row as Record<string, unknown>;
    if (VIS.has(String(rec.mine))) out[id].mine = rec.mine as CounterVis;
    if (VIS.has(String(rec.opp))) out[id].opp = rec.opp as CounterVis;
  }
  return out;
}

/** 龙打出计数：Firestone 同源核实卡（HSJSON 2026-08） */
export const DRAGON_COUNTER_CARDS: ReadonlySet<string> = counterTable('DRAGON_COUNTER_CARDS');

/**
 * 挖掘层级计数：卡文含 Excavate a treasure / you've Excavated / you Excavate。
 * 不含仅名字撞车的 Excavated Evil（LOE_111）与 Dredge 的 Excavation Specialist（TSC_911）。
 */
export const EXCAVATE_COUNTER_CARDS: ReadonlySet<string> = counterTable('EXCAVATE_COUNTER_CARDS');

/**
 * 尸体计数协同：非死亡骑士职业也会消耗尸体的已核实卡。
 * DK 本体走职业 Auto，不把整套 DK 卡再抄进白名单。
 */
export const CORPSE_COUNTER_CARDS: ReadonlySet<string> = counterTable('CORPSE_COUNTER_CARDS');

/**
 * 学派计数协同：卡文含 spell school(s) you've cast this game / haven't cast this game。
 * ID 经 HSJSON 2026-08 核实。
 */
export const SCHOOL_COUNTER_CARDS: ReadonlySet<string> = counterTable('SCHOOL_COUNTER_CARDS');

/**
 * 古神克苏恩（OG / 时光之穴）协同。不含破碎的克苏恩（DMF_254，走碎片计数）。
 * Firestone `containsCthun`：卡文含 C'Thun 或 OG_280，排除 NEW_CTHUN_CARD_IDS。
 */
export const CTHUN_COUNTER_CARDS: ReadonlySet<string> = counterTable('CTHUN_COUNTER_CARDS');

/** 破碎的克苏恩本体（四件套走 PLAYED_CTHUN_* 标签） */
export const CTHUN_SHATTERED_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'CTHUN_SHATTERED_COUNTER_CARDS',
);

/**
 * 青玉魔像召唤卡。Firestone 用 referencedTags 含 JADE_GOLEM；此处为 HSJSON 已核实白名单。
 */
export const JADE_COUNTER_CARDS: ReadonlySet<string> = counterTable('JADE_COUNTER_CARDS');

/** 迦拉克隆本体（含升级）+ 祈求协同。Firestone GALAKROND_CARD_IDS + Kronx + Invoke 卡。 */
export const GALAKROND_COUNTER_CARDS: ReadonlySet<string> = counterTable('GALAKROND_COUNTER_CARDS');

/** 弹跳机器人（构筑 BOT_283；不含战棋 BGS_028） */
export const POGO_COUNTER_CARDS: ReadonlySet<string> = counterTable('POGO_COUNTER_CARDS');

/** 岗哨打出计数：三座岗哨本身 */
export const WATCH_POST_CARDS: ReadonlySet<string> = counterTable('WATCH_POST_CARDS');

/** 岗哨 Auto：岗哨 + 卡戈尔（Firestone watchpost.cards） */
export const WATCH_POST_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'WATCH_POST_COUNTER_CARDS',
);

/** 圣契打出计数。Firestone LIBRAM_IDS（不含剧情/佣兵）。 */
export const LIBRAM_CARDS: ReadonlySet<string> = counterTable('LIBRAM_CARDS');

/** 圣契 Auto：圣契 + 莉亚德琳 */
export const LIBRAM_COUNTER_CARDS: ReadonlySet<string> = counterTable('LIBRAM_COUNTER_CARDS');

/** 遗物打出计数。Firestone RELIC_IDS。 */
export const RELIC_CARDS: ReadonlySet<string> = counterTable('RELIC_CARDS');

/** 遗物 Auto：遗物 + 工匠希莫斯 */
export const RELIC_COUNTER_CARDS: ReadonlySet<string> = counterTable('RELIC_COUNTER_CARDS');

/** 深渊诅咒：希拉克丝邪教徒 */
export const ABYSSAL_COUNTER_CARDS: ReadonlySet<string> = counterTable('ABYSSAL_COUNTER_CARDS');

/** 深渊诅咒手牌衍生物 */
export const ABYSSAL_CURSE_TOKENS: ReadonlySet<string> = counterTable('ABYSSAL_CURSE_TOKENS');

export function cthunPiecesCount(eye: number, body: number, maw: number, heart: number): number {
  return (eye > 0 ? 1 : 0) + (body > 0 ? 1 : 0) + (maw > 0 ? 1 : 0) + (heart > 0 ? 1 : 0);
}

/** 战棋金卡 / 三连体：一条算 3 张池份 */
export function bgPoolBaseId(cardId: string): string {
  return cardId.replace(/_G$/i, '');
}

/**
 * 战棋共享池每酒馆等级份数（T1–T7）。
 * 出处（2026-09-09 核对）：
 * - Hearthstone Wiki「Battlegrounds」条目的「Tavern Tier / Copies of each minion」表
 *   （https://hearthstone.wiki.gg/wiki/Battlegrounds），本日抓取实读为
 *   1→15、2→15、3→13、4→11、5→9、6→7、7→5；该表在 wiki 上标注了官方出处引用。
 * - `@firestone-hs/reference-data` 3.0.204 与 `@firestone-hs/simulate-bgs-battle` 1.1.737
 *   均未收录每等级份数常量（grep copies / pool 只有 IS_BACON_POOL_MINION 等标签），
 *   无法交叉核对；本表为单一来源，改版后需重新核对。
 * 注意本仓库旧值把 T1 写成 16（2019 上线时的口径），现行为 15。
 * 单人模式份数；Duos 另有一套（wiki 另表），本表不覆盖。表锁见 bgPool.test。
 */
export const BG_POOL_COPIES_BY_TIER: Readonly<Record<number, number>> = {
  1: 15,
  2: 15,
  3: 13,
  4: 11,
  5: 9,
  6: 7,
  7: 5,
};

/** 表内最高酒馆等级；更高等级视为未知，不再按 T1 口径估计。 */
export const BG_POOL_MAX_TIER = 7;

/** 酒馆等级未知（无 techLevel）时的份数：取 T1 口径，只在调用方明确无 tier 时使用。 */
export const BG_POOL_DEFAULT_COPIES = BG_POOL_COPIES_BY_TIER[1];

/**
 * 某等级的池份数。tier 缺省 / 非数值 → 默认份数；表外等级（0、8+）→ undefined，
 * 调用方应当隐藏「剩余」而不是拿 T1 份数去减。
 */
export function bgPoolCopiesForTier(tier?: number): number | undefined {
  if (tier == null || !Number.isFinite(tier)) return BG_POOL_DEFAULT_COPIES;
  return BG_POOL_COPIES_BY_TIER[Math.floor(tier)];
}

/** 剩余份数；份数未知（表外等级）→ undefined，调用方不显示「剩余」。 */
export function bgPoolRemaining(seen: number, copies?: number): number | undefined {
  if (copies == null) return undefined;
  return Math.max(0, copies - Math.max(0, seen));
}

export function titanAbilitiesUsed(u1: number, u2: number, u3: number): number {
  return (u1 > 0 ? 1 : 0) + (u2 > 0 ? 1 : 0) + (u3 > 0 ? 1 : 0);
}

export function idsTouchCounter(cardIds: Iterable<string>, table: ReadonlySet<string>): boolean {
  for (const id of cardIds) {
    if (table.has(stripSetPrefix(id))) return true;
  }
  return false;
}

/** 已打牌次：CORE_/VAN_ 归一化后累加（Pogo / 岗哨 / 圣契 / 遗物） */
export function countPlayedAgainst(
  played: Iterable<string> | Map<string, number>,
  table: ReadonlySet<string>,
): number {
  let n = 0;
  if (played instanceof Map) {
    for (const [id, count] of played) {
      if (table.has(stripSetPrefix(id))) n += count;
    }
    return n;
  }
  for (const id of played) {
    if (table.has(stripSetPrefix(id))) n++;
  }
  return n;
}

/** 已打牌次：按卡库 mechanics（奥秘等），id 不做表驱动白名单 */
export function countPlayedWithMechanic(
  played: Iterable<string> | Map<string, number>,
  mechanic: string,
  lookup: (id: string) => { mechanics?: readonly string[] } | undefined,
): number {
  let n = 0;
  if (played instanceof Map) {
    for (const [id, count] of played) {
      if (cardHasMechanic(lookup(id), mechanic)) n += count;
    }
    return n;
  }
  for (const id of played) {
    if (cardHasMechanic(lookup(id), mechanic)) n++;
  }
  return n;
}

/** 已打出指定学派法术张数 */
export function countPlayedSpellSchool(
  played: Iterable<string> | Map<string, number>,
  school: string,
  lookup: (id: string) => { type?: string; spellSchool?: string } | undefined,
): number {
  const want = school.toUpperCase();
  const hit = (id: string): boolean => {
    const c = lookup(id);
    return (
      (c?.type ?? '').toUpperCase() === 'SPELL' && (c?.spellSchool ?? '').toUpperCase() === want
    );
  };
  let n = 0;
  if (played instanceof Map) {
    for (const [id, count] of played) {
      if (hit(id)) n += count;
    }
    return n;
  }
  for (const id of played) {
    if (hit(id)) n++;
  }
  return n;
}

/** 场上指定 controller 带某 mechanic 的随从数（星舰零件） */
export function countInPlayWithMechanic(
  minions: Iterable<{ controller: number; cardId: string }>,
  controller: number,
  mechanic: string,
  lookup: (id: string) => { mechanics?: readonly string[] } | undefined,
): number {
  let n = 0;
  for (const m of minions) {
    if (m.controller !== controller) continue;
    if (cardHasMechanic(lookup(m.cardId), mechanic)) n++;
  }
  return n;
}

/** 日志玩家实体上的计数器标签 → 内部字段 */
export type PlayerCounterTagKind =
  | 'corpses'
  | 'corpsesSpent'
  | 'excavate'
  | 'maxResources'
  | 'overloadOwed'
  | 'overloadLocked'
  | 'overloadGame'
  | 'heroPower'
  | 'jade'
  | 'invoke'
  | 'cthunAtk'
  | 'cthunHp'
  | 'cthunEye'
  | 'cthunBody'
  | 'cthunMaw'
  | 'cthunHeart'
  | 'imbue'
  | 'starship';

const PLAYER_COUNTER_TAG_KINDS: ReadonlySet<string> = new Set<PlayerCounterTagKind>([
  'corpses',
  'corpsesSpent',
  'excavate',
  'maxResources',
  'overloadOwed',
  'overloadLocked',
  'overloadGame',
  'heroPower',
  'jade',
  'invoke',
  'cthunAtk',
  'cthunHp',
  'cthunEye',
  'cthunBody',
  'cthunMaw',
  'cthunHeart',
  'imbue',
  'starship',
]);

/** 玩家实体标签 → 计数器种类（外置表；未知 kind 丢弃） */
export const PLAYER_COUNTER_TAGS: Record<string, PlayerCounterTagKind> = Object.fromEntries(
  Object.entries(stringRecord(COUNTER_FILE?.playerCounterTags)).filter(([, kind]) =>
    PLAYER_COUNTER_TAG_KINDS.has(kind),
  ),
) as Record<string, PlayerCounterTagKind>;

export function cardHasMechanic(
  card: { mechanics?: readonly string[] } | undefined,
  mechanic: string,
): boolean {
  return !!card?.mechanics?.some((m) => m.toUpperCase() === mechanic.toUpperCase());
}

export function cardIsElemental(card: { races?: readonly string[] } | undefined): boolean {
  return !!card?.races?.some((r) => r.toUpperCase() === 'ELEMENTAL');
}

/** 本局已打出随从的不重复种族（万灵节/动物园）；ALL 不计入。 */
export function uniqueMinionRaces(
  cardIds: Iterable<string>,
  lookup: (id: string) => { type?: string; races?: readonly string[] } | undefined,
): string[] {
  const set = new Set<string>();
  for (const id of cardIds) {
    const card = lookup(id);
    if (!card) continue;
    if (card.type && card.type.toUpperCase() !== 'MINION') continue;
    for (const race of card.races ?? []) {
      const key = race.toUpperCase();
      if (key && key !== 'ALL') set.add(key);
    }
  }
  return [...set].sort();
}

/* ======================================================================
 * 2026-09 扩充：对标 Firestone libs/game-state/src/lib/counters/impl 的 81 项实现，
 * 只挑纯日志可得者（无内存/无附魔标签依赖）。协同白名单 = Firestone `cards`
 * 列表 + 少量 HSJSON 卡文核实补充（逐条注明）；ID 均经 HSJSON 2026-09 核实。
 * ====================================================================== */

/** 本局法术总数协同（Firestone spells-played.cards） */
export const SPELLS_PLAYED_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'SPELLS_PLAYED_COUNTER_CARDS',
);

/** 连击牌计数协同（Firestone combo-cards-played：Rhyme Spinner） */
export const COMBO_COUNTER_CARDS: ReadonlySet<string> = counterTable('COMBO_COUNTER_CARDS');

/** 他职业牌计数协同（Firestone：Snatch and Grab；补 Contraband Stash——卡文「其他职业的卡牌」HSJSON 核实） */
export const OTHER_CLASS_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'OTHER_CLASS_COUNTER_CARDS',
);

/** 洗入牌库次数协同（Firestone cards-shuffled-into-deck） */
export const SHUFFLED_COUNTER_CARDS: ReadonlySet<string> = counterTable('SHUFFLED_COUNTER_CARDS');

/** 发现次数协同（Firestone discovers：Alien Encounters） */
export const DISCOVER_COUNTER_CARDS: ReadonlySet<string> = counterTable('DISCOVER_COUNTER_CARDS');

/** 英雄攻击次数协同（Firestone shockspitter：哮雷龙鹰 / 裂魔者库尔特鲁斯） */
export const HERO_ATTACK_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'HERO_ATTACK_COUNTER_CARDS',
);

/** 元素连续回合协同（Firestone elemental-streak；补 Lamplighter VAC_442——卡文同口径） */
export const ELEMENTAL_STREAK_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'ELEMENTAL_STREAK_COUNTER_CARDS',
);

/** 地标使用次数协同（Firestone locations-used：Seaside Giant） */
export const LOCATIONS_USED_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'LOCATIONS_USED_COUNTER_CARDS',
);

/** 己方回合受伤协同（Firestone damage-taken-on-your-turn） */
export const DAMAGE_ON_TURN_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'DAMAGE_ON_TURN_COUNTER_CARDS',
);

/** 龙召唤数协同（Firestone dragons-summoned：Fye） */
export const DRAGONS_SUMMONED_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'DRAGONS_SUMMONED_COUNTER_CARDS',
);

/** 海盗召唤数协同（Firestone pirates-summoned：Hooktusk） */
export const PIRATES_SUMMONED_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'PIRATES_SUMMONED_COUNTER_CARDS',
);

/**
 * 树人衍生物全集（HSJSON 2026-09 name=Treant 的随从，含佣兵/剧情变体；
 * Firestone 用 reference-data isTreant 标记，本地无该字段故按 id 表）。
 */
export const TREANT_TOKEN_IDS: ReadonlySet<string> = counterTable('TREANT_TOKEN_IDS');

/** 树人召唤协同（Firestone treant：Cultivation 栽培） */
export const TREANT_COUNTER_CARDS: ReadonlySet<string> = counterTable('TREANT_COUNTER_CARDS');

/** 树人阵亡协同（Firestone treant-dead：Splintered Reality / Mulchmuncher） */
export const TREANT_DEAD_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'TREANT_DEAD_COUNTER_CARDS',
);

/** 土灵魔像衍生物（TTN_900t） */
export const EARTHEN_GOLEM_IDS: ReadonlySet<string> = counterTable('EARTHEN_GOLEM_IDS');

/** 土灵魔像召唤协同（Firestone earthen-golem） */
export const EARTHEN_GOLEM_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'EARTHEN_GOLEM_COUNTER_CARDS',
);

/** 不稳定的骷髅衍生物 */
export const VOLATILE_SKELETON_IDS: ReadonlySet<string> = counterTable('VOLATILE_SKELETON_IDS');

/** 不稳定的骷髅阵亡协同（Firestone volatile-skeleton：克尔苏加德两形态） */
export const VOLATILE_SKELETON_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'VOLATILE_SKELETON_COUNTER_CARDS',
);

/** 艾尔文野猪（自身即协同：10 只阵亡装备巨剑） */
export const ELWYNN_BOAR_IDS: ReadonlySet<string> = counterTable('ELWYNN_BOAR_IDS');

/** 混乱触须（Firestone chaotic-tendril 只列 YOG_514；补四张生成源——卡文 HSJSON 核实） */
export const CHAOTIC_TENDRIL_IDS: ReadonlySet<string> = counterTable('CHAOTIC_TENDRIL_IDS');
export const CHAOTIC_TENDRIL_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'CHAOTIC_TENDRIL_COUNTER_CARDS',
);

/** 无界空宇（Firestone ceaseless-expanse；基础费 100，双方抽/用/毁事件各减 1） */
export const CEASELESS_COUNTER_CARDS: ReadonlySet<string> = counterTable('CEASELESS_COUNTER_CARDS');
export const CEASELESS_BASE_COST = 100;

/** 手牌龙数协同（Firestone dragons-in-hand：Fly Off the Shelves） */
export const DRAGONS_IN_HAND_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'DRAGONS_IN_HAND_COUNTER_CARDS',
);

/** 非起始卡组牌协同（Firestone cards-played-not-in-starting-deck：法力巨人 / 科技恐龙） */
export const NOT_IN_DECK_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'NOT_IN_DECK_COUNTER_CARDS',
);

/** 本局过载总量协同（Firestone overload-this-game：Haywire Hornswog） */
export const OVERLOAD_GAME_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'OVERLOAD_GAME_COUNTER_CARDS',
);

/** 法术法力协同（Firestone naga-giant：纳迦巨人） */
export const SPELL_MANA_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'SPELL_MANA_COUNTER_CARDS',
);

/**
 * 圣契减费来源：打出即生效的战吼（Firestone 按玩家附魔 BT_020e/BT_026e/GDB_726e 计；
 * 本地不跟踪玩家级附魔，改按「已打出 + 亡语阵亡」近似，GDB_721/GDB_726 的亡语在其
 * 进墓地时再 +1）。
 */
export const LIBRAM_REDUCTION_ON_PLAY: Readonly<Record<string, number>> = {
  BT_020: 1, // Aldor Attendant 奥尔多侍从
  BT_026: 2, // Aldor Truthseeker 奥尔多真理追寻者
  GDB_721: 1, // Interstellar Wayfarer 星际旅行者（战吼）
  GDB_726: 1, // Interstellar Starslicer 斩星巨刃（战吼）
};
/**
 * 亡语减费：随从 / 武器进墓地各 +1。武器从 PLAY 进墓地由 trackerCs.collectGrave 记成
 * kind='died'（C-02 之前只记随从，GDB_726 这条是死路径）。
 */
export const LIBRAM_REDUCTION_ON_DEATH: Readonly<Record<string, number>> = {
  GDB_721: 1, // 亡语
  GDB_726: 1, // 武器亡语
};

/** 圣契减费 Auto：圣契本体 + 减费源 */
export const LIBRAM_REDUCTION_COUNTER_CARDS: ReadonlySet<string> = counterTable(
  'LIBRAM_REDUCTION_COUNTER_CARDS',
);

/** 已打牌次：按卡库 type（SPELL / MINION …） */
export function countPlayedWithType(
  played: Iterable<string> | Map<string, number>,
  type: string,
  lookup: (id: string) => { type?: string } | undefined,
): number {
  const want = type.toUpperCase();
  const hit = (id: string): boolean => (lookup(id)?.type ?? '').toUpperCase() === want;
  let n = 0;
  if (played instanceof Map) {
    for (const [id, count] of played) {
      if (hit(id)) n += count;
    }
    return n;
  }
  for (const id of played) {
    if (hit(id)) n++;
  }
  return n;
}

/**
 * 他职业牌打出次数（Firestone cards-played-from-another-class 同口径）：
 * 卡牌职业集非空、非中立，且与本方职业无交集。本方职业未知时不下结论（0）。
 */
export function countPlayedOtherClass(
  played: Iterable<string> | Map<string, number>,
  klass: string | undefined,
  lookup: (id: string) => { cardClass?: string; classes?: readonly string[] } | undefined,
): number {
  if (!klass) return 0;
  const mine = klass.toUpperCase();
  const foreign = (id: string): boolean => {
    const card = lookup(id);
    if (!card) return false;
    const classes = [card.cardClass, ...(card.classes ?? [])]
      .map((c) => (c ?? '').toUpperCase())
      .filter((c) => c && c !== 'NEUTRAL');
    if (classes.length === 0) return false;
    return !classes.includes(mine);
  };
  let n = 0;
  if (played instanceof Map) {
    for (const [id, count] of played) {
      if (foreign(id)) n += count;
    }
    return n;
  }
  for (const id of played) {
    if (foreign(id)) n++;
  }
  return n;
}

/** 墓地阵亡数（kind=died）按 id 表累加（CORE_/VAN_ 归一） */
export function countDiedAgainst(
  grave: Iterable<{ cardId: string; count: number; kind: string }>,
  table: ReadonlySet<string>,
): number {
  let n = 0;
  for (const g of grave) {
    if (g.kind !== 'died') continue;
    if (table.has(stripSetPrefix(g.cardId))) n += g.count;
  }
  return n;
}

/** 手牌中命中种族的张数（身份未知的手牌跳过） */
export function countHandWithRace(
  hand: Iterable<string | undefined>,
  race: string,
  lookup: (id: string) => { races?: readonly string[] } | undefined,
): number {
  const want = race.toUpperCase();
  let n = 0;
  for (const id of hand) {
    if (!id) continue;
    if (lookup(id)?.races?.some((r) => r.toUpperCase() === want)) n++;
  }
  return n;
}

/** 圣契减费合计：打出表 × 次数 + 亡语表 × 阵亡次数 */
export function libramReductionTotal(
  played: Map<string, number>,
  grave: Iterable<{ cardId: string; count: number; kind: string }>,
): number {
  let total = 0;
  for (const [id, count] of played) {
    const per = LIBRAM_REDUCTION_ON_PLAY[stripSetPrefix(id)];
    if (per) total += per * count;
  }
  for (const g of grave) {
    if (g.kind !== 'died') continue;
    const per = LIBRAM_REDUCTION_ON_DEATH[stripSetPrefix(g.cardId)];
    if (per) total += per * g.count;
  }
  return total;
}

/** 元素连续回合展示值：已完成的连续回合 + 本回合（已打元素则 +1） */
export function elementalStreakDisplay(completed: number, thisTurn: number): number {
  return Math.max(0, completed) + (thisTurn > 0 ? 1 : 0);
}

/** 无界空宇本局事件数：双方已打出 + 已抽 + 阵亡随从（Firestone 同口径近似，缺弃/磨） */
export function ceaselessEvents(o: {
  myPlayed: number;
  oppPlayed: number;
  myDrawn: number;
  oppDrawn: number;
  myDied: number;
  oppDied: number;
}): number {
  return o.myPlayed + o.oppPlayed + o.myDrawn + o.oppDrawn + o.myDied + o.oppDied;
}

/** 无界空宇当前费用 = max(0, 100 − 事件数) */
export function ceaselessCost(events: number): number {
  return Math.max(0, CEASELESS_BASE_COST - Math.max(0, events));
}

/** Map 计数求和 */
export function sumCounts(map: Map<string, number>): number {
  let n = 0;
  for (const v of map.values()) n += v;
  return n;
}

/* ======================================================================
 * 规则表登记（C-12）：ruleTables.test 用 HSJSON 快照逐 id 核对存在性与表语义。
 * src 以 Firestone counters/impl 为准的表也写 HSJSON——id 与卡文都以 HSJSON 为核对源。
 * ====================================================================== */
const HSJSON = 'HSJSON enUS cards.json';
const FS = 'Firestone 18.13.9 counters/impl + HSJSON enUS cards.json';
const V = COUNTER_FILE?.verified ?? '2026-09-09';

export const SPECIAL_COUNTER_RULE_TABLES: readonly RuleTable[] = [
  ruleTable('DRAGON_COUNTER_CARDS', HSJSON, V, DRAGON_COUNTER_CARDS, { textPattern: /dragon/i }),
  ruleTable('EXCAVATE_COUNTER_CARDS', HSJSON, V, EXCAVATE_COUNTER_CARDS, {
    textPattern: /excavat/i,
  }),
  ruleTable('CORPSE_COUNTER_CARDS', HSJSON, V, CORPSE_COUNTER_CARDS, { textPattern: /corpse/i }),
  ruleTable('SCHOOL_COUNTER_CARDS', HSJSON, V, SCHOOL_COUNTER_CARDS, {
    textPattern: /spell school/i,
  }),
  ruleTable('CTHUN_COUNTER_CARDS', FS, V, CTHUN_COUNTER_CARDS, {
    namePatternOrText: /c'thun/i,
  }),
  ruleTable('CTHUN_SHATTERED_COUNTER_CARDS', FS, V, CTHUN_SHATTERED_COUNTER_CARDS, {
    namePattern: /shattered/i,
  }),
  ruleTable('JADE_COUNTER_CARDS', FS, V, JADE_COUNTER_CARDS, { namePatternOrText: /jade/i }),
  // 迦拉克隆流派整套出自「巨龙降临」（DRAGONS）：用系列锁表比卡文更可靠——
  // 涌动的风暴 DRG_216 / 心灵掠夺者卡赫基 DRG_308 的卡文不含 Invoke 字样，但同属该流派。
  ruleTable('GALAKROND_COUNTER_CARDS', FS, V, GALAKROND_COUNTER_CARDS, { set: 'DRAGONS' }),
  ruleTable('POGO_COUNTER_CARDS', FS, V, POGO_COUNTER_CARDS, { namePattern: /pogo/i }),
  ruleTable('WATCH_POST_CARDS', FS, V, WATCH_POST_CARDS, {
    types: ['MINION'],
    namePattern: /watch post/i,
  }),
  ruleTable('WATCH_POST_COUNTER_CARDS', FS, V, WATCH_POST_COUNTER_CARDS, {
    namePatternOrText: /watch post/i,
  }),
  ruleTable('LIBRAM_CARDS', FS, V, LIBRAM_CARDS, { namePattern: /^libram of/i }),
  ruleTable('LIBRAM_COUNTER_CARDS', FS, V, LIBRAM_COUNTER_CARDS, {
    namePatternOrText: /libram/i,
    // 莉亚德琳复制「本局施放于友方角色的法术」，圣契正是这类；卡文不点名圣契
    exceptions: ['BT_334'],
  }),
  ruleTable('RELIC_CARDS', FS, V, RELIC_CARDS, { types: ['SPELL'], namePattern: /^relic of/i }),
  // 遗物流派整套出自「纳斯利亚堡的悬案」（REVENDRETH）；工匠希莫斯三张的 HSJSON
  // 卡文是 {0}{1}{2} 模板占位符，卡文匹配对它们无意义，改用系列锁表。
  ruleTable('RELIC_COUNTER_CARDS', FS, V, RELIC_COUNTER_CARDS, { set: 'REVENDRETH' }),
  ruleTable('ABYSSAL_COUNTER_CARDS', FS, V, ABYSSAL_COUNTER_CARDS, {
    textPattern: /abyssal curse/i,
  }),
  ruleTable('ABYSSAL_CURSE_TOKENS', FS, V, ABYSSAL_CURSE_TOKENS, {
    namePattern: /^abyssal curse$/i,
  }),
  ruleTable('SPELLS_PLAYED_COUNTER_CARDS', FS, V, SPELLS_PLAYED_COUNTER_CARDS, {
    textPattern: /spell/i,
  }),
  ruleTable('COMBO_COUNTER_CARDS', FS, V, COMBO_COUNTER_CARDS, { textPattern: /combo/i }),
  ruleTable('OTHER_CLASS_COUNTER_CARDS', FS, V, OTHER_CLASS_COUNTER_CARDS, {
    textPattern: /class/i,
  }),
  ruleTable('SHUFFLED_COUNTER_CARDS', FS, V, SHUFFLED_COUNTER_CARDS, { textPattern: /shuffl/i }),
  ruleTable('DISCOVER_COUNTER_CARDS', FS, V, DISCOVER_COUNTER_CARDS, {
    textPattern: /discover/i,
  }),
  ruleTable('HERO_ATTACK_COUNTER_CARDS', FS, V, HERO_ATTACK_COUNTER_CARDS, {
    textPattern: /attack/i,
  }),
  ruleTable('ELEMENTAL_STREAK_COUNTER_CARDS', FS, V, ELEMENTAL_STREAK_COUNTER_CARDS, {
    textPattern: /elemental/i,
  }),
  ruleTable('LOCATIONS_USED_COUNTER_CARDS', FS, V, LOCATIONS_USED_COUNTER_CARDS, {
    textPattern: /location/i,
  }),
  ruleTable('DAMAGE_ON_TURN_COUNTER_CARDS', FS, V, DAMAGE_ON_TURN_COUNTER_CARDS, {
    textPattern: /damage/i,
  }),
  ruleTable('DRAGONS_SUMMONED_COUNTER_CARDS', FS, V, DRAGONS_SUMMONED_COUNTER_CARDS, {
    textPattern: /dragon/i,
  }),
  ruleTable('PIRATES_SUMMONED_COUNTER_CARDS', FS, V, PIRATES_SUMMONED_COUNTER_CARDS, {
    textPattern: /pirate/i,
  }),
  ruleTable('TREANT_TOKEN_IDS', HSJSON, V, TREANT_TOKEN_IDS, {
    types: ['MINION'],
    namePattern: /^treant$/i,
  }),
  ruleTable('TREANT_COUNTER_CARDS', FS, V, TREANT_COUNTER_CARDS, { textPattern: /treant/i }),
  ruleTable('TREANT_DEAD_COUNTER_CARDS', FS, V, TREANT_DEAD_COUNTER_CARDS, {
    textPattern: /treant/i,
  }),
  ruleTable('EARTHEN_GOLEM_IDS', HSJSON, V, EARTHEN_GOLEM_IDS, {
    types: ['MINION'],
    namePattern: /^earthen golem$/i,
  }),
  ruleTable('EARTHEN_GOLEM_COUNTER_CARDS', FS, V, EARTHEN_GOLEM_COUNTER_CARDS, {
    // 卡文写的是 "Earthen"（衍生物名才是 Earthen Golem），别把 golem 也要求上
    namePatternOrText: /earthen/i,
  }),
  ruleTable('VOLATILE_SKELETON_IDS', HSJSON, V, VOLATILE_SKELETON_IDS, {
    types: ['MINION'],
    namePattern: /^volatile skeleton$/i,
  }),
  // 不稳定的骷髅流派整套出自 REVENDRETH；克尔苏加德两形态卡文同为模板占位符。
  ruleTable('VOLATILE_SKELETON_COUNTER_CARDS', FS, V, VOLATILE_SKELETON_COUNTER_CARDS, {
    set: 'REVENDRETH',
  }),
  ruleTable('ELWYNN_BOAR_IDS', FS, V, ELWYNN_BOAR_IDS, {
    types: ['MINION'],
    namePattern: /^elwynn boar$/i,
  }),
  ruleTable('CHAOTIC_TENDRIL_IDS', FS, V, CHAOTIC_TENDRIL_IDS, {
    namePattern: /^chaotic tendril$/i,
  }),
  ruleTable('CHAOTIC_TENDRIL_COUNTER_CARDS', FS, V, CHAOTIC_TENDRIL_COUNTER_CARDS, {
    namePatternOrText: /tendril/i,
  }),
  ruleTable('CEASELESS_COUNTER_CARDS', FS, V, CEASELESS_COUNTER_CARDS, {
    namePattern: /ceaseless expanse/i,
  }),
  ruleTable('DRAGONS_IN_HAND_COUNTER_CARDS', FS, V, DRAGONS_IN_HAND_COUNTER_CARDS, {
    textPattern: /dragon/i,
  }),
  ruleTable('NOT_IN_DECK_COUNTER_CARDS', FS, V, NOT_IN_DECK_COUNTER_CARDS, {
    textPattern: /didn't start in your deck/i,
  }),
  ruleTable('OVERLOAD_GAME_COUNTER_CARDS', FS, V, OVERLOAD_GAME_COUNTER_CARDS, {
    textPattern: /overload/i,
  }),
  ruleTable('SPELL_MANA_COUNTER_CARDS', FS, V, SPELL_MANA_COUNTER_CARDS, {
    textPattern: /spells/i,
  }),
  ruleTable('LIBRAM_REDUCTION_ON_PLAY', FS, V, Object.keys(LIBRAM_REDUCTION_ON_PLAY), {
    textPattern: /libram/i,
  }),
  ruleTable('LIBRAM_REDUCTION_ON_DEATH', FS, V, Object.keys(LIBRAM_REDUCTION_ON_DEATH), {
    mechanic: 'DEATHRATTLE',
    textPattern: /libram/i,
  }),
];
