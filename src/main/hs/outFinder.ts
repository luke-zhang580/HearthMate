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
import { ruleTable, type RuleTable } from './ruleMeta';
import { loadRuleFile, objectRecord } from './ruleData';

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

const GENPOOL_FILE = loadRuleFile<{
  generated?: { src?: string; verified?: string; rules?: Record<string, GenPoolFilter> };
  manual?: { src?: string; verified?: string; rules?: Record<string, GenPoolFilter> };
}>('genPool.json', 'hearthmate.rules.genPool/1');

/** 由 scripts/build-genpool.mjs 从 HSJSON 扫出的声明式生成 / 发现池（外置表） */
export const GENERATED_GENPOOL: Record<string, GenPoolFilter> = objectRecord<GenPoolFilter>(
  GENPOOL_FILE?.generated?.rules,
);
export const GENERATED_GENPOOL_VERIFIED = GENPOOL_FILE?.generated?.verified ?? '';

/** 手写补充规则（对局内集合 / token 固定集），与生成表合并成 GENPOOL_RULES。 */
export const MANUAL_GENPOOL: Record<string, GenPoolFilter> = objectRecord<GenPoolFilter>(
  GENPOOL_FILE?.manual?.rules,
);

export const GENPOOL_RULES: Record<string, GenPoolFilter> = {
  ...GENERATED_GENPOOL,
  ...MANUAL_GENPOOL,
};

/** 规则表登记（C-12）：生成表的核对日期由 build-genpool.mjs 写入。 */
export const GENPOOL_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'GENERATED_GENPOOL',
    GENPOOL_FILE?.generated?.src ??
      'HSJSON enUS cards.collectible.json via scripts/build-genpool.mjs',
    GENERATED_GENPOOL_VERIFIED || '2026-09-09',
    Object.keys(GENERATED_GENPOOL),
  ),
  ruleTable(
    'MANUAL_GENPOOL',
    GENPOOL_FILE?.manual?.src ?? 'HSJSON enUS cards.json',
    GENPOOL_FILE?.manual?.verified ?? '2026-09-09',
    Object.keys(MANUAL_GENPOOL),
  ),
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
