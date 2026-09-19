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
import { loadRuleFile, objectRecord, stringRecord } from './ruleData';

export type PoolKind = 'resurrect' | 'deathrattle' | 'murloc' | 'mech' | 'taunt';

const POOL_FILE = loadRuleFile<{
  pool?: { src?: string; verified?: string; rules?: Record<string, string> };
  drawPool?: { src?: string; verified?: string; rules?: Record<string, DrawPoolFilter> };
}>('poolRules.json', 'hearthmate.rules.poolRules/1');

const POOL_KINDS: ReadonlySet<string> = new Set<PoolKind>([
  'resurrect',
  'deathrattle',
  'murloc',
  'mech',
  'taunt',
]);

/** 墓地池查询卡 → 池种类（外置表 data/rules/poolRules.json） */
export const POOL_RULES: Record<string, PoolKind> = Object.fromEntries(
  Object.entries(stringRecord(POOL_FILE?.pool?.rules)).filter(([, kind]) => POOL_KINDS.has(kind)),
) as Record<string, PoolKind>;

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

/** 抽牌 / 牌库检索查询卡 → 声明式过滤器（外置表 data/rules/poolRules.json） */
export const DRAW_POOL_RULES: Record<string, DrawPoolFilter> = objectRecord<DrawPoolFilter>(
  POOL_FILE?.drawPool?.rules,
);

export function drawPoolOf(cardId: string): DrawPoolFilter | undefined {
  return DRAW_POOL_RULES[normalizePoolId(cardId)];
}

/** 本模块规则表登记（C-12）：查询卡都是随从 / 法术 / 武器 / 英雄牌，池内成员不在表里。 */
export const POOL_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'POOL_RULES',
    POOL_FILE?.pool?.src ?? 'HSJSON enUS cards.json',
    POOL_FILE?.pool?.verified ?? '2026-09-09',
    Object.keys(POOL_RULES),
    { types: ['MINION', 'SPELL'] },
  ),
  ruleTable(
    'DRAW_POOL_RULES',
    POOL_FILE?.drawPool?.src ?? 'HSJSON enUS cards.json',
    POOL_FILE?.drawPool?.verified ?? '2026-09-09',
    Object.keys(DRAW_POOL_RULES),
    { types: ['MINION', 'SPELL', 'WEAPON', 'HERO', 'LOCATION'] },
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
