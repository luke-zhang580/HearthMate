/**
 * 手牌/场面「减费或改牌库」联动：列出当前仍受影响的牌（剩余牌库或手牌）。
 * 只收录能用声明式过滤器编码的卡；查询 id 不含 CORE_/VAN_（与抽牌池同口径）。
 */
import { stripSetPrefix } from '../../shared/cardId.js';
import { cardMatchesDrawPool, type DrawPoolCard, type DrawPoolFilter } from './poolRules';
import { ruleTable, type RuleTable } from './ruleMeta';
import { loadRuleFile, objectRecord } from './ruleData';

export type DeckAffectKind = 'costReduce' | 'buff';
export type DeckAffectSource = 'deck' | 'hand';

export interface DeckAffectRule extends DrawPoolFilter {
  affect: DeckAffectKind;
  source: DeckAffectSource;
}

const AFFECT_FILE = loadRuleFile<{
  src?: string;
  verified?: string;
  rules?: Record<string, DeckAffectRule>;
}>('deckAffect.json', 'hearthmate.rules.deckAffect/1');

const AFFECT_KINDS: ReadonlySet<string> = new Set<DeckAffectKind>(['costReduce', 'buff']);
const AFFECT_SOURCES: ReadonlySet<string> = new Set<DeckAffectSource>(['deck', 'hand']);

/**
 * 外置表（data/rules/deckAffect.json）：过滤器表示「它会改 / 抽的那类牌」。
 * 与 DRAW_POOL 重叠时，tracker 在抽牌池结果上挂 affect，不另造一份假列表。
 * affect / source 非法的条目直接丢弃——错的联动列表比没有更坏。
 */
export const DECK_AFFECT_RULES: Record<string, DeckAffectRule> = Object.fromEntries(
  Object.entries(objectRecord<DeckAffectRule>(AFFECT_FILE?.rules)).filter(
    ([, rule]) => AFFECT_KINDS.has(rule.affect) && AFFECT_SOURCES.has(rule.source),
  ),
);

/** 规则表登记（C-12） */
export const DECK_AFFECT_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'DECK_AFFECT_RULES',
    AFFECT_FILE?.src ?? 'HSJSON enUS cards.json',
    AFFECT_FILE?.verified ?? '2026-09-09',
    Object.keys(DECK_AFFECT_RULES),
    { types: ['MINION', 'SPELL', 'WEAPON'] },
  ),
];

export function deckAffectOf(cardId: string): DeckAffectRule | undefined {
  return DECK_AFFECT_RULES[stripSetPrefix(cardId)];
}

export function deckAffectHeadingKey(kind: DeckAffectKind | undefined): string {
  if (kind === 'costReduce') return 'pop.costReduce';
  if (kind === 'buff') return 'pop.deckBuff';
  return 'pop.affected';
}

export function cardMatchesDeckAffect(
  card: DrawPoolCard & { name: string },
  rule: DeckAffectRule,
): boolean {
  return cardMatchesDrawPool(card, rule);
}
