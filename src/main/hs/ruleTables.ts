/**
 * 全部硬编码卡牌 id 规则表的登记汇总（C-12）。
 * ruleTables.test 与 scripts/build-rule-fixture.mjs 都从这里取表：
 * 前者逐表校验 id 存在与语义，后者按表内 id 从 HearthstoneJSON 抽取夹具。
 * 新增规则表时在对应模块登记并加进这里，否则不受核对保护。
 */
import { DECK_AFFECT_RULE_TABLES } from './deckAffect';
import { ORACLE_RULE_TABLES } from './oracles';
import { GENPOOL_RULE_TABLES } from './outFinder';
import { POOL_RULE_TABLES } from './poolRules';
import type { RuleTable } from './ruleMeta';
import { SECRET_RULE_TABLES } from './secrets';
import { SPECIAL_COUNTER_RULE_TABLES } from './specialCounters';

export const ALL_RULE_TABLES: readonly RuleTable[] = [
  ...POOL_RULE_TABLES,
  ...GENPOOL_RULE_TABLES,
  ...ORACLE_RULE_TABLES,
  ...DECK_AFFECT_RULE_TABLES,
  ...SECRET_RULE_TABLES,
  ...SPECIAL_COUNTER_RULE_TABLES,
];

/** 全部表引用的 id 去重集合（供夹具生成） */
export function allRuleCardIds(): string[] {
  const set = new Set<string>();
  for (const t of ALL_RULE_TABLES) for (const id of t.ids) set.add(id);
  return [...set].sort();
}
