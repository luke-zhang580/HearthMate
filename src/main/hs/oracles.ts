/**
 * 对局 Oracle：查询卡 → 已观测集合（不是发现/生成池）。
 * id 不含 CORE_/VAN_（查询时归一化）。无名称启发式。
 *
 * tess：本局我方打出的「其他职业」牌（不含中立、不含自身职业）。Tess Greymane / Contraband Stash。
 * mixtape：本局对手从手牌打出的已知牌（同 cardId 去重）。
 * held3：持有期间施放的法术（Sivara / Tidepool Pupil 最多 3 张；Hedra / Mantle Shaper 不封顶）。
 * 按次入账，同名不去重；弹回手开始新持有期。
 * fizzle：快照手牌；打出前为当前手牌，战吼后为冻结快照。
 * macaw：将重复的上一个战吼随从（不含自身）。
 * 未知身份只计数量，不推断。
 */
import { stripSetPrefix } from '../../shared/cardId.js';
import { ruleTable, type RuleTable } from './ruleMeta';
import { loadRuleFile, stringRecord } from './ruleData';

export type OracleKind = 'tess' | 'mixtape' | 'held3' | 'fizzle' | 'macaw';

const ORACLE_FILE = loadRuleFile<{
  src?: string;
  verified?: string;
  rules?: Record<string, string>;
  heldCap?: Record<string, number>;
}>('oracles.json', 'hearthmate.rules.oracles/1');

const ORACLE_KINDS: ReadonlySet<string> = new Set<OracleKind>([
  'tess',
  'mixtape',
  'held3',
  'fizzle',
  'macaw',
]);

/** 外置表（data/rules/oracles.json）；未知 kind 一律丢弃，不让脏数据进查询路径 */
export const ORACLE_RULES: Record<string, OracleKind> = Object.fromEntries(
  Object.entries(stringRecord(ORACLE_FILE?.rules)).filter(([, kind]) => ORACLE_KINDS.has(kind)),
) as Record<string, OracleKind>;

/** 重放上限：Sivara / Pupil 为 3，其余按实际持有期全记 */
const ORACLE_HELD_CAP: Record<string, number> = Object.fromEntries(
  Object.entries(
    (ORACLE_FILE?.heldCap && typeof ORACLE_FILE.heldCap === 'object'
      ? ORACLE_FILE.heldCap
      : {}) as Record<string, unknown>,
  ).filter((entry): entry is [string, number] => typeof entry[1] === 'number' && entry[1] > 0),
);

/** 规则表登记（C-12） */
export const ORACLE_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'ORACLE_RULES',
    ORACLE_FILE?.src ?? 'HSJSON enUS cards.json',
    ORACLE_FILE?.verified ?? '2026-09-09',
    Object.keys(ORACLE_RULES),
    { types: ['MINION', 'SPELL'] },
  ),
];

export function oracleBaseId(cardId: string): string {
  return stripSetPrefix(cardId);
}

export function oracleOf(cardId: string): OracleKind | undefined {
  return ORACLE_RULES[oracleBaseId(cardId)];
}

/** Sivara / Pupil 重放上限 3；其余 held3 查询卡按实际持有期全记 */
export function heldOracleCap(cardId: string): number {
  return ORACLE_HELD_CAP[oracleBaseId(cardId)] ?? Number.POSITIVE_INFINITY;
}
