import { ruleGameBuild } from './ruleData';

/**
 * 规则表来源规范（C-12）：每张硬编码卡牌 id 表都登记为一条 RuleTable，
 * 带 `src`（数据来源）与 `verified`（最近一次逐 id 核对日期）；
 * ruleTables.test 用 fixtures/ruleCards.json（HearthstoneJSON 快照）逐表校验
 * 「id 存在」与「类型 / 机制 / 名称符合表语义」，改卡或拼错 id 时在测试里报警，
 * 不再靠注释里的「已核实」维持。
 */

/** 表语义约束：全部可选，缺省只检查 id 存在。 */
export interface RuleExpect {
  /** 允许的卡牌类型（MINION / SPELL / WEAPON / HERO / LOCATION …） */
  types?: readonly string[];
  /** 必须带的机制标签 */
  mechanic?: string;
  /** 名称须命中 */
  namePattern?: RegExp;
  /** 名称或卡文任一命中即可（协同白名单常用：卡文提到该机制） */
  namePatternOrText?: RegExp;
  /** 卡文须命中 */
  textPattern?: RegExp;
  /** 全表必须来自同一系列（如迦拉克隆流派整套出自 DRAGONS） */
  set?: string;
  /**
   * 免检 id：语义联系确实存在但不在卡名 / 卡文里（HSJSON 卡文是模板占位符，
   * 或协同关系只体现在游戏机制上）。每条都要在登记处写明理由；id 存在性仍然照查。
   */
  exceptions?: readonly string[];
}

export interface RuleTable {
  /** 表名（导出常量名） */
  name: string;
  /** 数据来源，如 'HSJSON enUS cards.json' / 'Firestone counters/impl' */
  src: string;
  /** 逐 id 核对日期 YYYY-MM-DD */
  verified: string;
  /** 表内全部卡牌 id（不含 CORE_/VAN_ 前缀的基础 id 或精确 token id） */
  ids: readonly string[];
  expect?: RuleExpect;
  /** 核对时所对照的游戏 / 客户端 build；缺省表示尚未登记 */
  gameBuild?: string;
  /** 上游数据抓取时间 ISO-8601；与 verified（人工核对日）分开 */
  fetchedAt?: string;
  /** 当前支持状态：完整 / 部分 / 暂不支持 */
  support?: 'full' | 'partial' | 'unsupported';
}

const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;

/** 登记一张规则表；`verified` 必须是 YYYY-MM-DD，写错在模块加载时就抛。 */
export function ruleTable(
  name: string,
  src: string,
  verified: string,
  ids: Iterable<string>,
  expect?: RuleExpect,
  meta?: Pick<RuleTable, 'gameBuild' | 'fetchedAt' | 'support'>,
): RuleTable {
  if (!DATE_RE.test(verified)) throw new Error(`ruleTable ${name}: verified 须为 YYYY-MM-DD`);
  // gameBuild 此前一直空着（审阅 §1.3-5）：规则表已外置，直接取 data/rules 文件头的
  // gameBuild，登记处不必再手写一遍；显式传入的优先。
  const gameBuild = meta?.gameBuild || ruleGameBuild();
  return {
    name,
    src,
    verified,
    ids: [...ids],
    ...(expect ? { expect } : {}),
    ...(gameBuild ? { gameBuild } : {}),
    ...(meta?.fetchedAt ? { fetchedAt: meta.fetchedAt } : {}),
    ...(meta?.support ? { support: meta.support } : {}),
  };
}
