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

export type OracleKind = 'tess' | 'mixtape' | 'held3' | 'fizzle' | 'macaw';

export const ORACLE_RULES: Record<string, OracleKind> = {
  GIL_598: 'tess', // Tess Greymane
  AV_405: 'tess', // Contraband Stash：重放 5 张本局打出的其他职业牌（同一已观测集）
  ETC_074: 'mixtape', // Mixtape
  TSC_087: 'held3', // Commander Sivara：重放持有期间最多 3 张法术
  VAC_304: 'held3', // Tidepool Pupil
  TSC_658: 'held3', // Hedra the Heretic：按持有期间每张法术的费用召唤
  DEEP_004: 'held3', // Mantle Shaper：持有期间每张法术减 1 费
  ETC_113: 'fizzle', // Photographer Fizzle
  ETC_113t: 'fizzle', // Fizzle's Snapshot
  DED_509: 'macaw', // Brilliant Macaw
};

/** 规则表登记（C-12） */
export const ORACLE_RULE_TABLES: readonly RuleTable[] = [
  ruleTable('ORACLE_RULES', 'HSJSON enUS cards.json', '2026-09-09', Object.keys(ORACLE_RULES), {
    types: ['MINION', 'SPELL'],
  }),
];

export function oracleBaseId(cardId: string): string {
  return stripSetPrefix(cardId);
}

export function oracleOf(cardId: string): OracleKind | undefined {
  return ORACLE_RULES[oracleBaseId(cardId)];
}

/** Sivara / Pupil 重放上限 3；其余 held3 查询卡按实际持有期全记 */
export function heldOracleCap(cardId: string): number {
  const id = oracleBaseId(cardId);
  if (id === 'TSC_087' || id === 'VAC_304') return 3;
  return Number.POSITIVE_INFINITY;
}
