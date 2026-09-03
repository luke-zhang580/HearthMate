import type { SimMinion } from './bgSim';
import { isBgSimProSupportedAnomaly } from './bgSimPro';
import { isBgTribeRaceInt, MAX_VALID_TRIBES, racesToValidTribes } from '../shared/bgTribes.js';

/** simulate-bg-battle 上限：防渲染进程用超大 iterations/board 打满主进程 CPU */
export const MAX_SIM_ITERATIONS = 5000;
/** 战棋单方场上随从上限 */
export const MAX_SIM_BOARD_SIZE = 7;
export const MAX_SIM_TIER = 7;
export const MAX_SIM_STAT = 100000;

const BOOL_KEYS = [
  'taunt',
  'divineShield',
  'poisonous',
  'venomous',
  'windfury',
  'reborn',
  'cleave',
  'megaWindfury',
] as const;

export function clampSimNum(v: unknown, lo: number, hi: number, dflt: number): number {
  const n = Number(v);
  if (!Number.isFinite(n)) return dflt;
  return Math.min(hi, Math.max(lo, n));
}

/** iterations 钳制到 [1, 5000]；缺省/非法时返回 undefined（用引擎默认 2000） */
export function sanitizeSimIterations(v: unknown): number | undefined {
  const n = Number(v);
  if (!Number.isFinite(n)) return undefined;
  return Math.min(MAX_SIM_ITERATIONS, Math.max(1, Math.floor(n)));
}

/** 英雄血量：正有限数钳到 MAX_SIM_STAT；否则视为未知 */
export function sanitizeSimHealth(v: unknown): number | undefined {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? Math.min(MAX_SIM_STAT, n) : undefined;
}

/** 正整数钳到 [1, max]；非法则 undefined */
export function sanitizeSimPositiveInt(v: unknown, max: number): number | undefined {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? Math.min(max, Math.floor(n)) : undefined;
}

/** 战棋英雄 cardId；非字符串或空串不传 */
export function sanitizeSimHeroId(v: unknown): string | undefined {
  if (typeof v !== 'string') return undefined;
  const id = v.slice(0, 64);
  return id || undefined;
}

/**
 * 重摆 IPC 的异常入参（P0-2）：只放行官方引擎白名单内的异常 cardId，
 * 名单外一律丢弃——fail-close 决策在 tracker/UI 层已做（simUnsupportedReason），
 * 这里是边界防御，防渲染进程递入未建模异常骗出伪精确结果。截断到 4。
 */
export function sanitizeSimAnomalies(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  return [
    ...new Set(
      v
        .filter((id): id is string => typeof id === 'string' && !!id)
        .map((id) => id.slice(0, 64))
        .filter((id) => isBgSimProSupportedAnomaly(id)),
    ),
  ].slice(0, 4);
}

/**
 * 异常局禁止回退 basic（P0-2）：basic 引擎不建模异常，pro 失败/超时时
 * 必须返回 null 让 UI 保持隐藏，而不是回退出一个系统性错误的估算。
 */
export function simBasicFallbackAllowed(anomalies: readonly string[]): boolean {
  return anomalies.length === 0;
}

/** 随从附魔 cardId 上限：防 IPC 撑大；与采集侧 8 条对齐 */
export const MAX_SIM_ENCHANTS = 8;

/**
 * 重摆 IPC 的 validTribes：只放行战棋部落 Race 正整数，截断到 10。
 * 空/非法 → undefined（未知，不传空数组；引擎空数组与「全落」同义，但调用方应保持缺省）。
 */
export function sanitizeSimValidTribes(v: unknown): number[] | undefined {
  if (!Array.isArray(v)) return undefined;
  const seen = new Set<number>();
  const out: number[] = [];
  for (const item of v.slice(0, MAX_VALID_TRIBES)) {
    const n = typeof item === 'number' ? item : typeof item === 'string' ? Number(item) : NaN;
    if (!isBgTribeRaceInt(n) || n <= 0 || seen.has(n)) continue;
    seen.add(n);
    out.push(n);
  }
  return out.length ? out.sort((a, b) => a - b) : undefined;
}

/**
 * 渲染层可能传 BACON_SUBSET 字符串（availableRaces）而非 Race 整型。
 * 映射失败或空集合 → undefined。
 */
export function sanitizeSimAvailableRaces(v: unknown): number[] | undefined {
  if (!Array.isArray(v)) return undefined;
  return racesToValidTribes(
    v.filter((id): id is string => typeof id === 'string' && !!id).map((id) => id.slice(0, 32)),
  );
}

/** 附魔 cardId 列表：每条 ≤64 字符、最多 8 条；非法/空 → undefined */
export function sanitizeSimEnchantCardIds(v: unknown): string[] | undefined {
  if (!Array.isArray(v)) return undefined;
  const out: string[] = [];
  for (const item of v.slice(0, MAX_SIM_ENCHANTS)) {
    if (typeof item !== 'string' || !item) continue;
    out.push(item.slice(0, 64));
    if (out.length >= MAX_SIM_ENCHANTS) break;
  }
  return out.length ? out : undefined;
}

/** 阵容净化：截断到 7 只、字段重建（有限数值 + 布尔），拒绝 NaN/Infinity/超长 cardId */
export function sanitizeSimBoard(input: unknown): SimMinion[] {
  if (!Array.isArray(input)) return [];
  const out: SimMinion[] = [];
  for (const item of input.slice(0, MAX_SIM_BOARD_SIZE)) {
    if (!item || typeof item !== 'object') continue;
    const src = item as Record<string, unknown>;
    const m: SimMinion = {
      cardId: String(src.cardId ?? '').slice(0, 64),
      atk: clampSimNum(src.atk, 0, MAX_SIM_STAT, 0),
      health: clampSimNum(src.health, 0, MAX_SIM_STAT, 0),
    };
    for (const k of BOOL_KEYS) {
      if (src[k]) m[k] = true;
    }
    if (src.cost !== undefined) m.cost = clampSimNum(src.cost, 0, 100, 1);
    if (src.techLevel !== undefined) m.techLevel = clampSimNum(src.techLevel, 1, 7, 1);
    const enchants = sanitizeSimEnchantCardIds(src.enchantCardIds);
    if (enchants) m.enchantCardIds = enchants;
    out.push(m);
  }
  return out;
}

export interface SanitizedSimBattle {
  mine: SimMinion[];
  opp: SimMinion[];
  myTier: number;
  oppTier: number;
  iterations: number | undefined;
  myHero?: string;
  oppHero?: string;
  myHealth?: number;
  oppHealth?: number;
  currentTurn?: number;
  numberOfPlayersAlive?: number;
  /** 白名单内的本局异常（净化后）；见 sanitizeSimAnomalies */
  anomalies: string[];
  /**
   * 本局可用部落 Race 整型；缺省=未知（不传空数组）。
   * 优先 validTribes 数值，否则从 availableRaces 字符串映射。
   */
  validTribes?: number[];
  searchBest: boolean;
}

/** simulate-bg-battle 入参：非对象当空盘，字段全部重建 */
export function parseSimBattlePayload(raw: unknown): SanitizedSimBattle {
  const src =
    raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as Record<string, unknown>) : {};
  return {
    mine: sanitizeSimBoard(src.mine),
    opp: sanitizeSimBoard(src.opp),
    myTier: clampSimNum(src.myTier, 1, MAX_SIM_TIER, 1),
    oppTier: clampSimNum(src.oppTier, 1, MAX_SIM_TIER, 1),
    iterations: sanitizeSimIterations(src.iterations),
    myHero: sanitizeSimHeroId(src.myHero),
    oppHero: sanitizeSimHeroId(src.oppHero),
    myHealth: sanitizeSimHealth(src.myHealth),
    oppHealth: sanitizeSimHealth(src.oppHealth),
    currentTurn: sanitizeSimPositiveInt(src.currentTurn, 100),
    numberOfPlayersAlive: sanitizeSimPositiveInt(src.numberOfPlayersAlive, 8),
    anomalies: sanitizeSimAnomalies(src.anomalies),
    validTribes:
      sanitizeSimValidTribes(src.validTribes) ?? sanitizeSimAvailableRaces(src.availableRaces),
    searchBest: src.searchBest === true,
  };
}

export function simKnownHealth(opts: {
  damageCapKnown: boolean;
  myHealth?: number;
  oppHealth?: number;
}): { mine: boolean; opp: boolean } {
  return {
    mine: opts.damageCapKnown && opts.myHealth != null,
    opp: opts.damageCapKnown && opts.oppHealth != null,
  };
}

export function simDamageCapKnown(damageCap: number | null | undefined): boolean {
  return damageCap !== undefined;
}

export function simProAllowed(mine: readonly SimMinion[], opp: readonly SimMinion[]): boolean {
  return !simBoardHasMegaWindfury(mine, opp);
}

export function simProResultReady<T>(pro: T | null | undefined): pro is T {
  return !!pro;
}

export function simBoardHasMegaWindfury(
  mine: readonly SimMinion[],
  opp: readonly SimMinion[],
): boolean {
  return mine.some((m) => m.megaWindfury) || opp.some((m) => m.megaWindfury);
}

/** overlay 重摆 / 手动模拟：把盘面卡映射成引擎字段（主进程仍会再走 sanitizeSimBoard） */
export function boardCardToSimMinion(c: {
  cardId: string;
  atk?: number;
  health?: number;
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
  enchantCardIds?: string[];
}): SimMinion {
  return {
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
    cost: c.cost,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
    enchantCardIds: c.enchantCardIds,
  };
}

export function boardToSimPayload(
  cards: readonly Parameters<typeof boardCardToSimMinion>[0][],
): SimMinion[] {
  return cards.map(boardCardToSimMinion);
}
