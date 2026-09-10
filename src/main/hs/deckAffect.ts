/**
 * 手牌/场面「减费或改牌库」联动：列出当前仍受影响的牌（剩余牌库或手牌）。
 * 只收录能用声明式过滤器编码的卡；查询 id 不含 CORE_/VAN_（与抽牌池同口径）。
 */
import { stripSetPrefix } from '../../shared/cardId.js';
import { cardMatchesDrawPool, type DrawPoolCard, type DrawPoolFilter } from './poolRules';
import { ruleTable, type RuleTable } from './ruleMeta';

export type DeckAffectKind = 'costReduce' | 'buff';
export type DeckAffectSource = 'deck' | 'hand';

export interface DeckAffectRule extends DrawPoolFilter {
  affect: DeckAffectKind;
  source: DeckAffectSource;
}

/**
 * 已核实：过滤器表示「它会改/抽的那类牌」。
 * 与 DRAW_POOL 重叠时，tracker 在抽牌池结果上挂 affect，不另造一份假列表。
 */
export const DECK_AFFECT_RULES: Record<string, DeckAffectRule> = {
  // —— 手牌减费 / 加成（点手牌看当前仍受影响的牌）——
  EX1_145: { affect: 'costReduce', source: 'hand', type: 'SPELL' }, // Preparation：下一张法术
  EX1_612: { affect: 'costReduce', source: 'hand', mechanic: 'SECRET' }, // Kirin Tor Mage：下一张奥秘
  BRM_028: { affect: 'costReduce', source: 'hand' }, // Emperor Thaurissan：手牌费用 -1
  AV_109: { affect: 'costReduce', source: 'hand', type: 'MINION' }, // To the Front!：本回合手牌随从 -2
  SW_315: { affect: 'buff', source: 'hand', type: 'MINION' }, // Alliance Bannerman：手牌随从 +1/+1
  // —— 牌库抽到后改费 / 加成（与 DRAW_POOL 重叠时挂 affectKind，不另造假列表）——
  ONY_017: { affect: 'costReduce', source: 'deck', type: 'MINION', race: 'DRAGON' }, // Horn of Wrathion
  ULD_726: { affect: 'costReduce', source: 'deck', mechanic: 'SECRET' }, // Ancient Mysteries：奥秘费用变为 1
  BT_002: { affect: 'costReduce', source: 'deck', type: 'SPELL' }, // Incanter's Flow：牌库法术 -1
  DAL_752: { affect: 'costReduce', source: 'deck', type: 'MINION' }, // Jepetto Joybuzz：抽到的随从费用变为 1
  DMF_069: { affect: 'buff', source: 'deck', type: 'MINION' }, // Claw Machine：抽到的随从 +3/+3
};

/** 规则表登记（C-12） */
export const DECK_AFFECT_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'DECK_AFFECT_RULES',
    'HSJSON enUS cards.json',
    '2026-09-09',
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
