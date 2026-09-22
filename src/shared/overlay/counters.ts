/**
 * 机制计数器：各计数器的 Auto 显示口径、数值文案，以及徽章区的补丁计划。
 * 口径与 renderer overlayHud 的 COUNTER_SPECS 一一对应，改这里就等于改上屏规则。
 */

/** 任一方已疲劳或牌库≤6 时显示疲劳徽章 */
export function fatigueAutoVisible(
  myFatigue: number,
  oppFatigue: number,
  deckLeft: number,
): boolean {
  return myFatigue > 0 || oppFatigue > 0 || deckLeft <= 6;
}

export function fatigueNextDamage(fatigue: number): number {
  return fatigue + 1;
}

/** 英雄技能次数：用过才自动显示 */
export function heroPowerAutoVisible(count: number): boolean {
  return count > 0;
}

/** 万灵节种族条：至少两种已打出随从种族才自动显示 */
export function menagerieAutoVisible(tribeCount: number): boolean {
  return tribeCount >= 2;
}

/** 本职业牌：非战棋且打出过才自动显示 */
export function classPlayedAutoVisible(count: number, bg: boolean): boolean {
  return !bg && count > 0;
}

/** 克苏恩 / 青玉那串：非战棋，有协同或已有数值才自动显示 */
export function cardSpecificCounterAuto(bg: boolean, value: number, synergy: boolean): boolean {
  return !bg && (value > 0 || synergy);
}

/** 深渊诅咒：只按该侧手牌伤害自动显示。邪教徒在我方、诅咒在对方手里，不能凭协同亮自己的 0。缺数隐藏。 */
export function abyssalAutoVisible(damage: number | undefined | null, bg: boolean): boolean {
  return !bg && damage != null && damage > 0;
}

const CTHUN_BASE_ATK = 6;

const CTHUN_BASE_HP = 6;

/** CTHUN_*_BUFF 是加成；本体 6/6（Firestone CthunParser：DEFAULT + tag） */
export function cthunBodyStats(atkBuff: number, hpBuff: number): { atk: number; hp: number } {
  return {
    atk: CTHUN_BASE_ATK + Math.max(0, atkBuff),
    hp: CTHUN_BASE_HP + Math.max(0, hpBuff),
  };
}

/** 下一个青玉体积：JADE_GOLEM 标签是已召唤次数，下一次 = tag+1 */
export function nextJadeSize(jadeTag: number): number {
  return Math.max(0, jadeTag) + 1;
}

/** 本局累计 + 本回合（有本回合才加括号） */
export function counterTurnSuffix(total: number, thisTurn: number): string {
  return thisTurn > 0 ? `${total} (${thisTurn})` : String(total);
}

export function manaCrystalLine(
  current: number | undefined,
  max: number | undefined,
): string | null {
  if (current == null && (max == null || max <= 0)) return null;
  if (current == null) return String(max);
  if (max == null || max <= 0) return String(current);
  return `${current}/${max}`;
}

/** 本回合剩余法力 = RESOURCES − RESOURCES_USED */
export function remainingMana(
  resources: number | undefined,
  used: number | undefined,
): number | undefined {
  if (resources == null || !Number.isFinite(resources)) return undefined;
  return Math.max(0, Math.floor(resources) - Math.max(0, Math.floor(used ?? 0)));
}

/** 武器攻/剩余耐久；缺一边则只出另一边 */
export function weaponAtkDurability(
  atk: number | undefined,
  durability: number | undefined,
  damage: number | undefined,
): string {
  const dur =
    durability == null
      ? undefined
      : Math.max(0, Math.floor(durability) - Math.max(0, Math.floor(damage ?? 0)));
  if (atk == null && dur == null) return '';
  if (atk == null) return String(dur);
  if (dur == null) return String(atk);
  return `${atk}/${dur}`;
}

/* ---- 2026-09 扩充计数器的 Auto 口径（renderer overlayHud COUNTER_SPECS 同口径）---- */

/** 只有协同卡（卡组 / 对手已打出或导入）才自动显示（Firestone `cards` 门控） */
export function synergyOnlyAuto(bg: boolean, synergy: boolean): boolean {
  return !bg && synergy;
}

/** 元素连击：协同卡，或对手侧已连续 ≥2 回合（Firestone opponent 口径） */
export function elementalStreakAuto(
  side: 'mine' | 'opp',
  streak: number,
  synergy: boolean,
  bg: boolean,
): boolean {
  return !bg && (synergy || (side === 'opp' && streak >= 2));
}

const CEASELESS_BASE_COST = 100;

/** 无界空宇徽章：当前费用 (事件数) */
export function ceaselessLabel(events: number): string {
  const n = Math.max(0, Math.floor(events));
  return `${Math.max(0, CEASELESS_BASE_COST - n)} (${n})`;
}

const NAGA_GIANT_BASE_COST = 20;

/** 纳迦巨人当前费用 = max(0, 20 − 法术花费法力) */
export function nagaGiantCost(spellMana: number): number {
  return Math.max(0, NAGA_GIANT_BASE_COST - Math.max(0, Math.floor(spellMana)));
}

/** 过载徽章：欠费/锁定（锁定为 0 不显示） */
export function overloadLabel(owed: number, locked: number): string {
  return `${owed}${locked ? `/${locked}` : ''}`;
}

/** 计数徽章一帧的可见集合（id 序即 DOM 序） */
export interface CounterBadgeItem {
  id: string;
  value: string;
  /**
   * 本侧牌库剩余张数。疲劳徽章的危险色按「各自的牌库」判断：对手侧徽章此前
   * 读的是我方 `deck.totalRemaining`，于是我方牌库见底时对手那枚也跟着变红。
   * 跟着 item 走（而不是渲染时现查 state），原位 patch 与整建两条路径才是同一个数。
   */
  deckLeft?: number;
}

type CountersPatchPlan = 'none' | 'values' | 'rebuild';

/**
 * O-07：计数徽章 patch 决策——
 * - id 序列与数值全同：什么都不做（不清 DOM、不读布局，tooltip 不被打断）；
 * - id 序列同、只有数值变：原位改 .counter-val；
 * - id 序列变（含首帧）：整建。
 */
export function countersPatchPlan(
  prev: readonly CounterBadgeItem[] | null,
  next: readonly CounterBadgeItem[],
): CountersPatchPlan {
  if (!prev) return next.length === 0 ? 'none' : 'rebuild';
  if (prev.length !== next.length) return 'rebuild';
  let valuesChanged = false;
  for (let i = 0; i < next.length; i++) {
    const a = prev[i]!;
    const b = next[i]!;
    if (a.id !== b.id) return 'rebuild';
    // deckLeft 只影响上色（疲劳危险色阈值 left<=3），值不变也要重涂
    if (a.value !== b.value || a.deckLeft !== b.deckLeft) valuesChanged = true;
  }
  return valuesChanged ? 'values' : 'none';
}

/** 计数徽章 title（悬停解释）：与 counterBadge 整建路径同口径，原位 patch 也用它 */
export function counterBadgeTitle(label: string, value: string, tip: string): string {
  return tip ? `${label} · ${value}\n${tip}` : `${label} · ${value}`;
}
