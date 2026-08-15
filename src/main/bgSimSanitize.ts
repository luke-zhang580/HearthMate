import type { SimMinion } from './bgSim';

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
}

/** simulate-bg-battle 入参：非对象当空盘，字段全部重建 */
export function parseSimBattlePayload(raw: unknown): SanitizedSimBattle {
  const src = raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as Record<string, unknown>) : {};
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

export function simBoardHasMegaWindfury(mine: readonly SimMinion[], opp: readonly SimMinion[]): boolean {
  return mine.some((m) => m.megaWindfury) || opp.some((m) => m.megaWindfury);
}
