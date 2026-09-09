import { MAX_SIM_ITERATIONS, type SimMinion } from './bgSim';
import { isBgSimProSupportedAnomaly, type SimSideExtras } from './bgSimPro';
import { isBgTribeRaceInt, MAX_VALID_TRIBES, racesToValidTribes } from '../shared/bgTribes.js';

/**
 * simulate-bg-battle 迭代上限：单源在 bgSim.MAX_SIM_ITERATIONS（引擎入口自身限流），
 * 这里只转发给 IPC 层调用方（B-20），不得另定义一份。
 */
export { MAX_SIM_ITERATIONS };
/** 战棋单方场上随从上限 */
export const MAX_SIM_BOARD_SIZE = 7;
/** 手牌随从上限（引擎 buildPlayer 同样截断到 10） */
export const MAX_SIM_HAND_SIZE = 10;
/** 任务奖励上限（引擎 buildPlayer 同样截断到 4） */
export const MAX_SIM_QUEST_REWARDS = 4;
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
 * 重摆 IPC 的异常入参（P0-2）：只放行官方引擎白名单内的异常 cardId。
 * 名单外的 id 不再静默丢弃后照常出胜率（B-13）：单独记入 rejected，
 * 由 IPC 层据此显式拒绝并返回原因 'anomaly'，与 tracker 自动模拟的 fail-close 同口径。
 * 两组各截断到 4、去空去重。
 */
export function splitSimAnomalies(v: unknown): { accepted: string[]; rejected: string[] } {
  if (!Array.isArray(v)) return { accepted: [], rejected: [] };
  const ids = [
    ...new Set(
      v.filter((id): id is string => typeof id === 'string' && !!id).map((id) => id.slice(0, 64)),
    ),
  ];
  return {
    accepted: ids.filter((id) => isBgSimProSupportedAnomaly(id)).slice(0, 4),
    rejected: ids.filter((id) => !isBgSimProSupportedAnomaly(id)).slice(0, 4),
  };
}

/** 兼容旧调用：只取白名单内的异常 */
export function sanitizeSimAnomalies(v: unknown): string[] {
  return splitSimAnomalies(v).accepted;
}

/**
 * 手动模拟（重摆 / 最佳站位 / 导入盘面）在 IPC 层的 fail-close 判定（B-13）。
 * 之前只有渲染层按钮守卫在挡：任何绕过 UI 的调用都能带着名单外异常 / Duo /
 * 饰品 / Dark Gift 骗出一份伪精确胜率。这里把判定收敛为纯函数：
 * - rejectedAnomalies 非空 → 'anomaly'（入参本身携带名单外异常）
 * - live（tracker 当前对局的不支持原因：duo / trinket / dark-gift / anomaly）原样返回
 * - 白名单异常 + 超级风怒：basic 不能回退（异常局）、pro 又不支持 → 'mega-windfury'（B-22 同款）
 */
export type SimBlockReason = 'duo' | 'trinket' | 'dark-gift' | 'anomaly' | 'mega-windfury';

export function simManualBlockReason(input: {
  rejectedAnomalies: readonly string[];
  anomalies: readonly string[];
  megaWindfury: boolean;
  live?: SimBlockReason;
}): SimBlockReason | undefined {
  if (input.rejectedAnomalies.length) return 'anomaly';
  if (input.live) return input.live;
  if (input.anomalies.length && input.megaWindfury) return 'mega-windfury';
  return undefined;
}

/** IPC 拒绝时的错误串：`unsupported:<reason>`；渲染层据此显示 bg.simUnsupported.<reason> */
export function simBlockError(reason: SimBlockReason): string {
  return `unsupported:${reason}`;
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
export function sanitizeSimBoard(
  input: unknown,
  maxSize: number = MAX_SIM_BOARD_SIZE,
): SimMinion[] {
  if (!Array.isArray(input)) return [];
  const out: SimMinion[] = [];
  for (const item of input.slice(0, maxSize)) {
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

/**
 * 单侧增强输入（B-02）：英雄技能 / 任务奖励 / 手牌 / 血宝石，全部字段重建。
 * 手牌走 sanitizeSimBoard（上限 10）并剥掉 megaWindfury——引擎 BoardEntity 无该字段，
 * 手牌不经过盘面级的超级风怒早拒（B-19），不能让它从手牌侧漏进 pro。
 * 无任何有效项 → undefined（与 tracker.bgSimExtrasFor 同口径）。
 */
export function sanitizeSimExtras(v: unknown): SimSideExtras | undefined {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return undefined;
  const src = v as Record<string, unknown>;
  const out: SimSideExtras = {};
  const hp = src.heroPower;
  if (hp && typeof hp === 'object' && !Array.isArray(hp)) {
    const cardId = sanitizeSimHeroId((hp as Record<string, unknown>).cardId);
    if (cardId) out.heroPower = { cardId, used: (hp as Record<string, unknown>).used === true };
  }
  if (Array.isArray(src.questRewards)) {
    const quests = [
      ...new Set(
        src.questRewards
          .filter((id): id is string => typeof id === 'string' && !!id)
          .map((id) => id.slice(0, 64)),
      ),
    ].slice(0, MAX_SIM_QUEST_REWARDS);
    if (quests.length) out.questRewards = quests;
  }
  const hand = sanitizeSimBoard(src.hand, MAX_SIM_HAND_SIZE).filter((m) => !!m.cardId);
  for (const m of hand) delete m.megaWindfury;
  if (hand.length) out.hand = hand;
  const gem = src.bloodGem;
  if (gem && typeof gem === 'object' && !Array.isArray(gem)) {
    const g = gem as Record<string, unknown>;
    const atk = Math.floor(clampSimNum(g.atk, 0, MAX_SIM_STAT, 0));
    const health = Math.floor(clampSimNum(g.health, 0, MAX_SIM_STAT, 0));
    if (atk > 0 || health > 0) out.bloodGem = { atk, health };
  }
  return out.heroPower || out.questRewards || out.hand || out.bloodGem ? out : undefined;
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
  /** 白名单内的本局异常（净化后）；见 splitSimAnomalies */
  anomalies: string[];
  /** 入参携带的名单外异常（B-13）：非空即须整体拒绝，不得只丢弃后照常出胜率 */
  rejectedAnomalies: string[];
  /**
   * 本局可用部落 Race 整型；缺省=未知（不传空数组）。
   * 优先 validTribes 数值，否则从 availableRaces 字符串映射。
   */
  validTribes?: number[];
  /** B-02：渲染层显式携带的增强输入（缺省时由主进程按 tracker 快照补齐） */
  myExtras?: SimSideExtras;
  oppExtras?: SimSideExtras;
  searchBest: boolean;
}

/** simulate-bg-battle 入参：非对象当空盘，字段全部重建 */
export function parseSimBattlePayload(raw: unknown): SanitizedSimBattle {
  const src =
    raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as Record<string, unknown>) : {};
  const anomalies = splitSimAnomalies(src.anomalies);
  // 幂等：ipcSchema 的 validator 已经 parse 过一遍，handler 再 parse 时 src.anomalies
  // 只剩白名单内的 id——被拒异常必须从上一轮的 rejectedAnomalies 里接力，否则
  // B-13 的显式拒绝在真实 IPC 路径上会被第二次 parse 洗掉。
  const rejectedAnomalies = [
    ...new Set([...anomalies.rejected, ...splitSimAnomalies(src.rejectedAnomalies).rejected]),
  ].slice(0, 4);
  const myExtras = sanitizeSimExtras(src.myExtras);
  const oppExtras = sanitizeSimExtras(src.oppExtras);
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
    anomalies: anomalies.accepted,
    rejectedAnomalies,
    validTribes:
      sanitizeSimValidTribes(src.validTribes) ?? sanitizeSimAvailableRaces(src.availableRaces),
    ...(myExtras ? { myExtras } : {}),
    ...(oppExtras ? { oppExtras } : {}),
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

/**
 * pro 引擎是否可接这组盘面：任一盘面（含 Duo 队友盘）带超级风怒即不可——
 * 该版本 BoardEntity 无 megaWindfury 字段。tracker 自动模拟与 IPC 手动模拟
 * 共用本判定（B-19：以前两处各写一份且 IPC 版不含队友盘）。
 */
export function simProAllowed(...boards: readonly (readonly SimMinion[])[]): boolean {
  return !simBoardHasMegaWindfury(...boards);
}

export function simProResultReady<T>(pro: T | null | undefined): pro is T {
  return !!pro;
}

export function simBoardHasMegaWindfury(...boards: readonly (readonly SimMinion[])[]): boolean {
  return boards.some((board) => board.some((m) => m.megaWindfury));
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
