/**
 * 奥秘助手的触发规则表：记录"我做了某动作而奥秘没有触发"时可以排除的奥秘。
 * key 为基础 cardId（核心系列 CORE_ 前缀在匹配时会被归一化）。
 * 不在表里的奥秘不会被自动排除（仍会显示在候选列表中，可手动排除），
 * 因此新卡/条件复杂的奥秘缺失时不会产生误判。
 *
 * 条件型奥秘（"动作发生但不一定触发"，如场满时镜像实体不生效）另见
 * SECRET_TRIGGER_CONDITIONS：仅当条件确认满足时才允许自动排除，
 * 无法确认时宁可漏排除也不误排除。
 */

import { stripSetPrefix } from '../../shared/cardId.js';
import { ruleTable, type RuleTable } from './ruleMeta';
import { loadRuleFile, objectRecord, stringListRecord, stringRecord, stringSet } from './ruleData';

export type SecretTrigger =
  | 'MINION_PLAYED' // 我方打出随从
  | 'SPELL_PLAYED' // 我方使用法术
  | 'ATTACK_HERO' // 我方攻击对方英雄（任意单位）
  | 'ATTACK_HERO_BY_MINION' // 我方随从攻击对方英雄
  | 'ATTACK_MINION' // 我方攻击对方随从
  | 'ATTACK_BY_MINION' // 我方随从发起攻击（任意目标）
  | 'ATTACK_ANY' // 我方发起任意攻击
  | 'OPP_MINION_DIED' // 对方随从死亡
  | 'END_MY_TURN' // 我方回合结束
  | 'CARD_DRAWN' // 我方从牌库抽牌（Shenanigans 第二张）
  | 'CARD_PLAYED' // 我方打出任意牌（Azerite Vein：本回合入手）
  | 'MINION_DEALT_DAMAGE'; // 我方随从单次造成伤害（powerLog damage 事件；清算 CS3_016 用）

const SECRET_FILE = loadRuleFile<{
  src?: string;
  verified?: string;
  triggers?: Record<string, string[]>;
  conditions?: Record<string, SecretConditionRule>;
  manualOnly?: string[];
  aliases?: Record<string, string>;
}>('secrets.json', 'hearthmate.rules.secrets/1');

const SECRET_TRIGGER_NAMES: ReadonlySet<string> = new Set<SecretTrigger>([
  'MINION_PLAYED',
  'SPELL_PLAYED',
  'ATTACK_HERO',
  'ATTACK_HERO_BY_MINION',
  'ATTACK_MINION',
  'ATTACK_BY_MINION',
  'ATTACK_ANY',
  'OPP_MINION_DIED',
  'END_MY_TURN',
  'CARD_DRAWN',
  'CARD_PLAYED',
  'MINION_DEALT_DAMAGE',
]);

/**
 * 奥秘触发表（外置 data/rules/secrets.json）。未知触发名一律丢弃：
 * 表脏了就少排除几张，绝不能按不认识的触发名误排除。
 */
export const SECRET_TRIGGERS: Record<string, SecretTrigger[]> = Object.fromEntries(
  Object.entries(stringListRecord(SECRET_FILE?.triggers))
    .map(([id, list]) => [id, list.filter((t): t is SecretTrigger => SECRET_TRIGGER_NAMES.has(t))])
    .filter(([, list]) => (list as SecretTrigger[]).length > 0),
) as Record<string, SecretTrigger[]>;

/*
 * ---- 伤害维度评估后仍维持「不自动排除」的奥秘（2026-08 逐条复核，宁可漏排除）----
 *
 * 寒冰屏障 Ice Block（EX1_295）：评估后明确放弃自动排除。
 *   「宣告致死伤害（PREDAMAGE ≥ 剩余生命+护甲）而奥秘未触发」的各分支：
 *   a) 英雄真死 → 对局结束，排除无意义；
 *   b) 寒冰屏障真在场 → 必然触发揭示，现有「触发揭示作废整批排除」机制已覆盖；
 *   c) 英雄存活且无揭示 → 只可能是免疫/伤害被其他效果改写/多段结算错位——
 *      恰好全部是必须防御「不排除」的歧义场景。
 *   即该排除唯一可达的信息分支就是它必须放弃的分支，收益为零、误排除风险为正。
 *   旁证：现版 HDT（master，2026-08 核实 Secrets/SecretsEventHandler.cs 全文）
 *   也没有 Ice Block 自动排除，PREDAMAGE 标签仅用于其自伤计数器的增量校验。
 *   因此本项目不解析 PREDAMAGE、不做寒冰屏障排除（仅手动）。
 *
 * 扰咒术 Spellbender（tt_010）：需「法术指定随从目标」信息（HDT 依赖 CARD_TARGET
 *   标签且要等 50ms 才稳定）；本项目不跟踪法术目标，不做。
 * 英雄技能奥秘（如 Dart Trap LOE_021）：无英雄技能语义事件流，不做。
 * Rigged Faire Game：需「奥秘方本回合是否受过伤」的 DAMAGE 增量+护甲减量合并口径，
 *   还需先后手回合号修正（HDT 用 FIRST_PLAYER 差一回合），未经真实日志实证，不做。
 */

/**
 * 触发条件上下文：由 tracker 在触发时刻采集。
 * 字段缺省（undefined）表示"无法确认"，此时条件型奥秘一律不排除。
 */
export interface SecretTriggerCtx {
  /** 奥秘所有者（对手）场上随从数 */
  ownerMinionsInPlay?: number;
  /** 奥秘所有者场上占格数（随从+地标；召唤类满场判定用，缺省回退随从数） */
  ownerBoardOccupancy?: number;
  /** 触发动作方（我方）场上随从数；MINION_PLAYED 时为打出该随从之前的数量 */
  actorMinionsInPlay?: number;
  /** 奥秘所有者手牌数 */
  ownerHandSize?: number;
  /** 动作方本回合已打出的牌数（抄袭用） */
  actorCardsPlayedThisTurn?: number;
  /** 动作方本回合已从牌库抽牌数（含本张；Shenanigans 用） */
  actorCardsDrawnThisTurn?: number;
  /**
   * 刚打出的牌是否本回合才入手（非调度/开局）。
   * 未知时省略，Azerite Vein 不得排除。
   */
  playedEnteredHandThisTurn?: boolean;
  /** 攻击事件：目标当前带圣盾（自动防御矩阵不触发） */
  targetHasDivineShield?: boolean;
  /** 攻击事件：攻击者是英雄（误导需要第三方可选目标） */
  attackerIsHero?: boolean;
  /** OPP_MINION_DIED：死亡随从带亡语（救赎/轮回可能被亡语召唤抢占场位） */
  diedHasDeathrattle?: boolean;
  /** 当前是动作方回合（绿洲盟军等排除 Hysteria 式敌回合攻击） */
  isActorTurn?: boolean;
  /**
   * 奥秘所有者场上有卡库未确认类型的实体。
   * 「恰好 N 个随从」类条件在未知实体存在时不得用下界计数下结论。
   */
  ownerHasUnknownInPlay?: boolean;
  /**
   * MINION_DEALT_DAMAGE：我方随从本次单笔造成的伤害量（DAMAGE 标签一次增量）。
   * 护甲吸收的部分不产生 DAMAGE 增量、多段/多目标不累加——单笔口径是真实
   * 造成量的下界，只会低估（漏排除方向安全）。未知时省略，清算不得排除。
   */
  minionDamageDealt?: number;
}

/**
 * 条件型奥秘的声明式条件（DSL）。动作发生 ≠ 一定触发，只有条件确认满足才可排除；
 * 任一子句无法确认（ctx 字段缺省）即整条判否，保留候选——宁可漏排除也不要误排除。
 *
 * 规则住在 data/rules/secrets.json 的 `conditions`：每条是 `{ all: [子句…] }`，
 * 子句只有下面这十来种算子。DSL 表达不了的条件写 `{ "impl": "code" }`，
 * 由 registerSecretCodeCondition 在代码里补一个 lambda 兜底；没补的按「永不排除」处理。
 */
export interface SecretConditionClause {
  op: string;
  /** 算子作用于奥秘方（owner）还是触发动作方（actor） */
  side?: 'owner' | 'actor';
  value?: number;
}

export interface SecretConditionRule {
  all?: SecretConditionClause[];
  /** DSL 覆盖不了：转交 SECRET_CODE_CONDITIONS 里的同 id lambda */
  impl?: 'code';
}

/** 奥秘方场上有空位（召唤类触发前提）：优先占格口径（随从+地标），缺省回退随从数 */
function ownerBoardFree(c: SecretTriggerCtx): boolean {
  const n = c.ownerBoardOccupancy ?? c.ownerMinionsInPlay;
  return n != null && n < 7;
}

function minionsOf(c: SecretTriggerCtx, side: 'owner' | 'actor'): number | undefined {
  return side === 'actor' ? c.actorMinionsInPlay : c.ownerMinionsInPlay;
}

/** 单条子句求值；所需 ctx 字段缺省一律 false（= 无法确认 = 不排除） */
function evalSecretClause(clause: SecretConditionClause, c: SecretTriggerCtx): boolean {
  const side = clause.side ?? 'owner';
  const value = clause.value;
  switch (clause.op) {
    case 'boardFree':
      return side === 'owner' && ownerBoardFree(c);
    case 'handLt': {
      const size = side === 'owner' ? c.ownerHandSize : undefined;
      return value != null && size != null && size < value;
    }
    case 'minionsAtLeast': {
      const n = minionsOf(c, side);
      return value != null && n != null && n >= value;
    }
    case 'minionsExactly': {
      const n = minionsOf(c, side);
      return value != null && n != null && n === value;
    }
    case 'boardFullyKnown':
      return side === 'owner' && c.ownerHasUnknownInPlay !== true;
    case 'actorPlayedAtLeast':
      return (
        value != null && c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= value
      );
    case 'actorDrawnAtLeast':
      return (
        value != null && c.actorCardsDrawnThisTurn != null && c.actorCardsDrawnThisTurn >= value
      );
    case 'attackerIsMinion':
      return c.attackerIsHero === false;
    case 'targetNoDivineShield':
      return c.targetHasDivineShield === false;
    case 'diedNoDeathrattle':
      return c.diedHasDeathrattle === false;
    case 'actorTurn':
      return c.isActorTurn === true;
    case 'playedEnteredHandThisTurn':
      return c.playedEnteredHandThisTurn === true;
    case 'minionDamageAtLeast':
      return value != null && c.minionDamageDealt != null && c.minionDamageDealt >= value;
    default:
      // 不认识的算子：整条判否，绝不当成「条件已满足」
      return false;
  }
}

/**
 * DSL 覆盖不了的条件的代码兜底（JSON 里标 `impl: 'code'`）。
 * 目前为空——现有条件都能用上面的算子表达；保留入口是为了新卡不必先扩 DSL。
 */
const SECRET_CODE_CONDITIONS = new Map<string, (ctx: SecretTriggerCtx) => boolean>();

/** 登记一条代码兜底条件（与 JSON 里的 `impl: 'code'` 配对） */
export function registerSecretCodeCondition(
  cardId: string,
  fn: (ctx: SecretTriggerCtx) => boolean,
): void {
  SECRET_CODE_CONDITIONS.set(cardId, fn);
}

/** 把一条 DSL 规则编译成判定函数 */
export function compileSecretCondition(
  cardId: string,
  rule: SecretConditionRule,
): (ctx: SecretTriggerCtx) => boolean {
  if (rule.impl === 'code') {
    return (ctx) => SECRET_CODE_CONDITIONS.get(cardId)?.(ctx) ?? false;
  }
  const clauses = Array.isArray(rule.all)
    ? rule.all.filter((c) => c && typeof c.op === 'string')
    : [];
  // 空规则等于「无条件」，但那应该写成不登记这条；出现即视为表脏，按永不排除处理
  if (!clauses.length) return () => false;
  return (ctx) => clauses.every((clause) => evalSecretClause(clause, ctx));
}

const CONDITIONAL_SECRETS: Record<string, (ctx: SecretTriggerCtx) => boolean> = Object.fromEntries(
  Object.entries(objectRecord<SecretConditionRule>(SECRET_FILE?.conditions)).map(([id, rule]) => [
    id,
    compileSecretCondition(id, rule),
  ]),
);

/**
 * 永不自动排除的奥秘（条件在日志里不可知或口径未实证；见上方评估注释）。
 * 这是唯一一份「仅手动」表达：SECRET_TRIGGER_CONDITIONS 里的常量 false 条件由此派生（C-07），
 * 只加 Set 不会漏条件，只加条件不会漏 UI 标记。
 */
export const SECRET_MANUAL_ONLY_IDS: ReadonlySet<string> = stringSet(SECRET_FILE?.manualOnly);

const NEVER = (): boolean => false;

export const SECRET_TRIGGER_CONDITIONS: Record<string, (ctx: SecretTriggerCtx) => boolean> = {
  ...CONDITIONAL_SECRETS,
  ...Object.fromEntries([...SECRET_MANUAL_ONLY_IDS].map((id) => [id, NEVER])),
};

/** 规则表登记（C-12）：触发表内全是奥秘法术；条件表 / 仅手动表必须是触发表的子集。 */
export const SECRET_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'SECRET_TRIGGERS',
    SECRET_FILE?.src ?? 'HSJSON enUS cards.json',
    SECRET_FILE?.verified ?? '2026-09-09',
    Object.keys(SECRET_TRIGGERS),
    { types: ['SPELL'], mechanic: 'SECRET' },
  ),
];

export interface SecretTriggerInfo {
  /** 会被哪些我方动作检验（触发表；空 = 不在表内） */
  triggers: SecretTrigger[];
  /** 不在触发表 / 明确永不自动排除：只能手动排除 */
  manualOnly: boolean;
  /** 动作发生也未必触发（满场 / 满手 / 出牌数等条件），排除更保守 */
  conditional: boolean;
}

/** 奥秘助手 UI 用：某候选会被哪类动作检验、是否仅手动、是否条件型 */
export function secretTriggerInfo(cardId: string): SecretTriggerInfo {
  const nid = normalizeSecretId(cardId);
  const triggers = SECRET_TRIGGERS[nid] ?? [];
  const manualOnly = triggers.length === 0 || SECRET_MANUAL_ONLY_IDS.has(nid);
  const conditional = !manualOnly && !!SECRET_TRIGGER_CONDITIONS[nid];
  return { triggers, manualOnly, conditional };
}

/**
 * 核心系列 / 复刻卡归一化到基础 id（触发表按基础 id 索引）。
 * 外置表 data/rules/secrets.json 的 `aliases`：如 Caverns of Time 狙击复刻 WON_018，
 * 前缀不是 CORE_/VAN_，剥前缀对不上 EX1_609。
 */
const SECRET_ID_ALIASES: Record<string, string> = stringRecord(SECRET_FILE?.aliases);

export function normalizeSecretId(cardId: string): string {
  const base = stripSetPrefix(cardId);
  return SECRET_ID_ALIASES[base] ?? base;
}

/** 触发 → 候选奥秘 id 的倒排索引（模块加载时建一次，不再每次触发重建 70 项表；C-15） */
const SECRETS_BY_TRIGGER: ReadonlyMap<SecretTrigger, readonly string[]> = (() => {
  const m = new Map<SecretTrigger, string[]>();
  for (const [id, triggers] of Object.entries(SECRET_TRIGGERS)) {
    for (const t of triggers) {
      const list = m.get(t);
      if (list) list.push(id);
      else m.set(t, [id]);
    }
  }
  return m;
})();

/**
 * 返回该动作可排除的奥秘列表。
 * 条件型奥秘仅在 ctx 能确认条件满足时列入；不传 ctx（或字段缺失）时一律保留。
 */
export function secretsEliminatedBy(trigger: SecretTrigger, ctx?: SecretTriggerCtx): string[] {
  const out: string[] = [];
  const c = ctx ?? {};
  for (const id of SECRETS_BY_TRIGGER.get(trigger) ?? []) {
    const cond = SECRET_TRIGGER_CONDITIONS[id];
    if (cond && !cond(c)) continue;
    out.push(id);
  }
  return out;
}

/**
 * 创建者 RELATED 全是奥秘时，返回归一化 id；混有非奥秘或空池则不下结论。
 */
export function secretIdsFromRelatedCards(
  related: readonly { id: string; type?: string; mechanics?: readonly string[] }[],
): string[] | undefined {
  if (!related.length) return undefined;
  const ids: string[] = [];
  const seen = new Set<string>();
  for (const c of related) {
    if (!c?.id) continue;
    if (c.type === 'ENCHANTMENT') continue;
    const isSecret = c.type === 'SPELL' && !!c.mechanics?.includes('SECRET');
    if (!isSecret) return undefined;
    const nid = normalizeSecretId(c.id);
    if (!nid || seen.has(nid)) continue;
    seen.add(nid);
    ids.push(nid);
  }
  return ids.length ? ids : undefined;
}

/**
 * 在职业池上把「来源不可能」的奥秘标成排除。
 * 允许集与职业池无交集时整表放弃（fail-close，不把候选洗空）。
 */
export function secretSourceEliminations(
  poolIds: readonly string[],
  allowed: readonly string[] | undefined,
): string[] {
  if (!allowed?.length || poolIds.length === 0) return [];
  const allow = new Set(allowed.map(normalizeSecretId));
  const out: string[] = [];
  for (const id of poolIds) {
    const nid = normalizeSecretId(id);
    if (!allow.has(nid)) out.push(nid);
  }
  if (out.length === poolIds.length) return [];
  return out;
}
