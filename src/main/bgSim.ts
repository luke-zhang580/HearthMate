import { BG_SIM_ITERS } from '../shared/bgView.js';
import type { BgSimSample } from './bgSimSample';
import type { SimMinion } from './types';

export type { SimMinion };
export interface SimResult {
  win: number;
  tie: number;
  loss: number;
  /** 官方引擎的一局样本回放摘要（仅 includeOutcomeSamples 时有） */
  sample?: BgSimSample;
  /** basic 引擎达到安全步数上限、无法判定的样本数；绝不能计为平局。 */
  unknown?: number;
  avgDmgDealt: number;
  avgDmgTaken: number;
  minDmgDealt?: number;
  maxDmgDealt?: number;
  minDmgTaken?: number;
  maxDmgTaken?: number;
  /** 对手被击杀 / 我方被击杀的模拟次数；生命未知时缺省 */
  lethalWin?: number;
  lethalLoss?: number;
  iterations: number;
  /**
   * 结果来源：'basic'=本简化引擎（估算，UI 须标「估算中/估算」）、
   * 'pro'=Firestone 官方引擎。两引擎出口必定填写；可选仅为兼容既有构造处。
   */
  engine?: 'basic' | 'pro';
  /** 卡库抓取时间（pro worker）；缺省表示未知 */
  cardsFetchedAt?: number;
  /** 使用了过期磁盘缓存或内存未刷新的卡库 */
  cardsStale?: boolean;
}

interface SimHealthContext {
  myHealth?: number;
  oppHealth?: number;
  /** 伤害上限口径是否可靠；false 时即使生命已知也不计算致死率。 */
  damageCapKnown?: boolean;
  /** null=已知当前无上限；number=本回合上限。 */
  damageCap?: number | null;
}

/** 与 Firestone 1.1.x 当前伤害上限规则一致；上下文不足返回 undefined。 */
export function getBgDamageCap(
  currentTurn: number | undefined,
  numberOfPlayersAlive: number | undefined,
  isDuos = false,
): number | null | undefined {
  if (
    !Number.isFinite(currentTurn) ||
    !Number.isFinite(numberOfPlayersAlive) ||
    Number(numberOfPlayersAlive) <= 0
  ) {
    return undefined;
  }
  if (Number(numberOfPlayersAlive) <= 4) return null;
  if (isDuos) return 15;
  if (Number(currentTurn) < 4) return 5;
  if (Number(currentTurn) < 8) return 10;
  return 15;
}

/** 发送给 renderer 的百分比与伤害摘要。 */
export interface SimSummary {
  win: number;
  tie: number;
  loss: number;
  /** 引擎实际完成的模拟局数，供 Electron 渲染层展示。 */
  iterations?: number;
  /** 一局样本回放摘要（官方引擎 includeOutcomeSamples）；UI 折叠展示 */
  sample?: BgSimSample;
  unknown?: number;
  engine?: 'basic' | 'pro';
  cardsFetchedAt?: number;
  cardsStale?: boolean;
  avgDamageDealt?: number;
  minDamageDealt?: number;
  maxDamageDealt?: number;
  avgDamageTaken?: number;
  minDamageTaken?: number;
  maxDamageTaken?: number;
  /** basic 为样本极值；pro 引擎为默认 10/90 分位区间。 */
  damageRangeKind?: 'min-max' | 'p10-p90';
  /** 击杀对手 / 我方阵亡概率（占全部模拟，0–100） */
  lethalFor?: number;
  lethalAgainst?: number;
  /**
   * 对手饰品在日志中不可见、无法证明其不存在：结果按「无对手饰品」模拟，
   * 存在乐观偏差（P3-31）。由 tracker 在出结果时标注；UI 应据此加提示。
   */
  trinketsUnknown?: boolean;
  /**
   * B-01：本次结果来自 pro 引擎失败 / 超时后的 basic 回退（已跑满 FULL_BASIC_ITERS），
   * 与「pro 尚未完成的占位估算」不同；UI 据此标注「官方引擎不可用，已用简化估算」。
   */
  proFallback?: boolean;
  /**
   * B-08：伤害上限口径未知（在场英雄生命不全）→ basic 隐藏致死率、pro 完全不封顶，
   * 伤害数值可能偏高。UI 据此标注「伤害未按上限封顶」。
   */
  damageCapUnknown?: boolean;
  /**
   * P2-37：样本数为 0（引擎早停 / 输入退化，win=tie=loss=unknown=0）时的显式「无数据」态。
   * 最大余数补齐在全 0 输入下会退化成四路平分并输出 25/25/25 这样既非真实又不自洽的假概率，
   * 与战棋模块处处 fail-close 的口径正好相反。带该标记的摘要**不得**当成概率下发：
   * 调用方应按「引擎不可用」走既有回退 / 隐藏通道。
   */
  noData?: true;
}

/** 模拟结果是否真的有样本（P2-37）：全 0 意味着没跑出任何一局，不能拿去算百分比。 */
export function simResultHasSamples(
  r: Pick<SimResult, 'win' | 'tie' | 'loss' | 'unknown'>,
): boolean {
  return r.win + r.tie + r.loss + (r.unknown ?? 0) > 0;
}

/** 摘要是否可作为概率展示（P2-37）；noData 摘要只应触发回退/隐藏 */
export function simSummaryUsable(s: Pick<SimSummary, 'noData'> | null | undefined): boolean {
  return !!s && !s.noData;
}

/** summarizeSimResult 的可选标注；见 SimSummary 同名字段 */
interface SimSummaryFlags {
  damageCapKnown?: boolean;
  proFallback?: boolean;
}

/** 0.01% 最大余数法百分比 + 可选伤害/致死摘要，自动模拟与重摆 IPC 共用。 */
export function summarizeSimResult(
  r: SimResult,
  knownHealth: { mine: boolean; opp: boolean } = { mine: false, opp: false },
  flags: SimSummaryFlags = {},
): SimSummary {
  // P2-37 零样本闸门：没有任何一局结果时不编数字，返回显式「无数据」态。
  // （bgSimPro.worker.toSimResult 在 won+tied+lost===0 时会把 iterations 回退成
  //  numberOfSimulations，正好构造出「分母非零、计数全 0」的输入。）
  if (!simResultHasSamples(r)) {
    const empty: SimSummary = { win: 0, tie: 0, loss: 0, noData: true };
    if (r.engine) empty.engine = r.engine;
    if (r.cardsFetchedAt != null) empty.cardsFetchedAt = r.cardsFetchedAt;
    if (r.cardsStale) empty.cardsStale = true;
    if (flags.damageCapKnown === false) empty.damageCapUnknown = true;
    if (flags.proFallback) empty.proFallback = true;
    return empty;
  }
  const total = Math.max(1, r.iterations);
  const counts = [r.win, r.tie, r.loss, r.unknown ?? 0];
  const rawUnits = counts.map((n) => (n / total) * 10_000);
  const units = rawUnits.map((value, index) => {
    const floor = Math.floor(value);
    return counts[index] > 0 ? Math.max(1, floor) : 0;
  });
  let delta = 10_000 - units.reduce((sum, value) => sum + value, 0);
  while (delta > 0) {
    let best = 0;
    for (let i = 1; i < units.length; i++) {
      if (rawUnits[i] - units[i] > rawUnits[best] - units[best]) best = i;
    }
    units[best]++;
    delta--;
  }
  while (delta < 0) {
    let best = -1;
    for (let i = 0; i < units.length; i++) {
      const minimum = counts[i] > 0 ? 1 : 0;
      if (units[i] <= minimum) continue;
      if (best < 0 || units[i] - rawUnits[i] > units[best] - rawUnits[best]) best = i;
    }
    if (best < 0) break;
    units[best]--;
    delta++;
  }
  const pct = units.map((value) => value / 100);
  const out: SimSummary = {
    win: pct[0],
    tie: pct[1],
    loss: pct[2],
    engine: r.engine,
    // 标题只在官方（pro）引擎路径展示迭代数；basic 没有对应标题，也避免扩大旧 VM。
    ...(r.engine === 'pro' ? { iterations: r.iterations } : {}),
  };
  if (r.sample) out.sample = r.sample;
  if (r.cardsFetchedAt != null) out.cardsFetchedAt = r.cardsFetchedAt;
  if (r.cardsStale) out.cardsStale = true;
  if ((r.unknown ?? 0) > 0) out.unknown = pct[3];
  const oneDecimal = (n: number): number => Math.round(n * 10) / 10;
  if (r.win > 0) {
    out.avgDamageDealt = oneDecimal(r.avgDmgDealt);
    if (r.minDmgDealt != null) out.minDamageDealt = r.minDmgDealt;
    if (r.maxDmgDealt != null) out.maxDamageDealt = r.maxDmgDealt;
  }
  if (r.loss > 0) {
    out.avgDamageTaken = oneDecimal(r.avgDmgTaken);
    if (r.minDmgTaken != null) out.minDamageTaken = r.minDmgTaken;
    if (r.maxDmgTaken != null) out.maxDamageTaken = r.maxDmgTaken;
  }
  if (r.win > 0 || r.loss > 0) {
    out.damageRangeKind = r.engine === 'pro' ? 'p10-p90' : 'min-max';
  }
  const visiblePercent = (count: number): number => {
    if (count <= 0) return 0;
    if (count >= total) return 100;
    return Math.max(0.01, Math.min(99.99, Math.round((count / total) * 10_000) / 100));
  };
  if (knownHealth.opp && r.lethalWin != null) out.lethalFor = visiblePercent(r.lethalWin);
  if (knownHealth.mine && r.lethalLoss != null) out.lethalAgainst = visiblePercent(r.lethalLoss);
  if (flags.damageCapKnown === false) out.damageCapUnknown = true;
  if (flags.proFallback) out.proFallback = true;
  return out;
}

/** 简单 LCG（Numerical Recipes 变体），可注入种子便于单测 */
export class Lcg {
  private state: number;
  constructor(seed: number) {
    this.state = seed >>> 0;
  }
  next(): number {
    this.state = (Math.imul(this.state, 1103515245) + 12345) >>> 0;
    return this.state;
  }
  /**
   * 返回 [0, n)。拒绝采样消除取模偏差（P3-31）：丢弃落在最后一个不完整
   * 分段（≥ 2^32 - 2^32 % n）的样本再取模，各值概率严格相等。
   * n 为盘面规模（≤14），拒绝概率 < n/2^32，均摊仍是一次 next()。
   */
  nextInt(n: number): number {
    if (n <= 1) return 0;
    const limit = 4294967296 - (4294967296 % n);
    let v = this.next();
    while (v >= limit) v = this.next();
    return v % n;
  }
}

interface Fighter {
  cardId: string;
  atk: number;
  health: number;
  taunt: boolean;
  divineShield: boolean;
  poisonous: boolean;
  venomousReady: boolean;
  windfury: boolean;
  /** 超级风怒：一轮 4 次攻击 */
  megaWindfury: boolean;
  /** 顺劈：溅射目标相邻随从 */
  cleave: boolean;
  /** 是否仍可触发复生 */
  rebornReady: boolean;
  /** 等级估算：优先真实 techLevel，缺失用 cost 兜底，至少 1 */
  tier: number;
}

export const FULL_BASIC_ITERS = BG_SIM_ITERS;
/** 引擎入口自身限流；不能只依赖 IPC 调用方校验。 */
export const MAX_SIM_ITERATIONS = 5000;
/**
 * pro 引擎可用时 basic 只作「估算中」即时占位：调用方未显式传 iterations 时
 * 用更低迭代数省 CPU（结果很快被 pro 覆盖）。由 bgSimPro.setBgSimProEnabled 联动。
 */
const PLACEHOLDER_ITERS = 500;
const DEFAULT_SEED = 0x2f6e2b1;
/** 防止异常对局死循环 */
const MAX_STEPS = 400;

let placeholderMode = false;

/** pro 引擎就绪与否的双轨成本开关；见 PLACEHOLDER_ITERS */
export function setBgSimPlaceholderMode(on: boolean): void {
  placeholderMode = on;
}

function toFighters(list: SimMinion[]): Fighter[] {
  const out: Fighter[] = [];
  for (const m of list) {
    const health = Math.max(0, m.health | 0);
    if (health <= 0) continue;
    out.push({
      cardId: m.cardId,
      atk: Math.max(0, m.atk | 0),
      health,
      taunt: !!m.taunt,
      divineShield: !!m.divineShield,
      poisonous: !!m.poisonous,
      venomousReady: !!m.venomous,
      windfury: !!m.windfury || !!m.megaWindfury,
      megaWindfury: !!m.megaWindfury,
      cleave: !!m.cleave,
      rebornReady: !!m.reborn,
      tier: Math.max(1, (m.techLevel ?? m.cost ?? 0) | 0) || 1,
    });
  }
  return out;
}

function cloneBoard(board: Fighter[]): Fighter[] {
  return board.map((f) => ({ ...f }));
}

function pickTarget(board: Fighter[], rng: Lcg): number {
  const taunts: number[] = [];
  for (let i = 0; i < board.length; i++) {
    if (board[i].taunt) taunts.push(i);
  }
  const pool = taunts.length > 0 ? taunts : null;
  if (pool) return pool[rng.nextInt(pool.length)];
  return rng.nextInt(board.length);
}

/** 单向伤害；返回是否真正穿盾造成了伤害。 */
function dealDamage(target: Fighter, atk: number, poisonous: boolean): boolean {
  if (atk <= 0) return false;
  if (target.divineShield) {
    target.divineShield = false;
    return false;
  }
  if (poisonous) {
    target.health = 0;
    return true;
  }
  target.health -= atk;
  return true;
}

/** 永久剧毒每次生效；毒性仅在第一次穿盾伤害时生效并消费。 */
function dealFrom(source: Fighter, target: Fighter): void {
  const useVenomous = source.venomousReady;
  const dealt = dealDamage(target, source.atk, source.poisonous || useVenomous);
  if (dealt && useVenomous) source.venomousReady = false;
}

/**
 * 攻击结算：主目标双方互相造成伤害，顺劈溅射 splash 只承受攻击方等量伤害、不反击。
 * 本引擎不建模攻击中途改变攻击力 / 剧毒状态的效果（dealDamage 只减 health、改圣盾），
 * 因此按当前字段顺序结算即等价于「同时结算」，无需另存开战前快照（B-18）。
 * 毒性由 dealFrom 在首次穿盾伤害后消费，且只影响后续攻击，不影响本次反击。
 */
function exchange(attacker: Fighter, defender: Fighter, splash: Fighter[]): void {
  dealFrom(attacker, defender);
  for (const s of splash) dealFrom(attacker, s);
  dealFrom(defender, attacker);
}

/** 复生后过滤死亡，保持相对顺序 */
function resolveDeaths(board: Fighter[]): void {
  for (const f of board) {
    if (f.health > 0) continue;
    if (f.rebornReady) {
      f.rebornReady = false;
      f.health = 1;
      f.divineShield = false;
    }
  }
  for (let i = board.length - 1; i >= 0; i--) {
    if (board[i].health <= 0) board.splice(i, 1);
  }
}

function findAttacker(board: Fighter[], startIdx: number): number {
  if (board.length === 0) return -1;
  const n = board.length;
  const start = ((startIdx % n) + n) % n;
  for (let k = 0; k < n; k++) {
    const i = (start + k) % n;
    if (board[i].atk > 0) return i;
  }
  return -1;
}

function anyCanAttack(board: Fighter[]): boolean {
  return board.some((f) => f.atk > 0);
}

function heroDmg(tavernTier: number, survivors: Fighter[]): number {
  let sum = Math.max(0, tavernTier | 0);
  for (const f of survivors) sum += f.tier;
  return sum;
}

interface FightOutcome {
  /** 1 我胜 / 0 平 / -1 我负 */
  result: 1 | 0 | -1;
  dmgDealt: number;
  dmgTaken: number;
  truncated?: boolean;
}

function fightOnce(
  mineIn: Fighter[],
  oppIn: Fighter[],
  myTier: number,
  oppTier: number,
  rng: Lcg,
): FightOutcome {
  const mine = cloneBoard(mineIn);
  const opp = cloneBoard(oppIn);

  if (mine.length === 0 && opp.length === 0) {
    return { result: 0, dmgDealt: 0, dmgTaken: 0 };
  }
  if (mine.length === 0) {
    return { result: -1, dmgDealt: 0, dmgTaken: heroDmg(oppTier, opp) };
  }
  if (opp.length === 0) {
    return { result: 1, dmgDealt: heroDmg(myTier, mine), dmgTaken: 0 };
  }
  const mineCanAttack = anyCanAttack(mine);
  const oppCanAttack = anyCanAttack(opp);
  // 双方都 0 攻才是真平。单边 0 攻不能短路判胜：毒性只生效一次，打不完大体格。
  if (!mineCanAttack && !oppCanAttack) {
    return { result: 0, dmgDealt: 0, dmgTaken: 0 };
  }

  // 先手：多随从方优先；相同则随机
  let myTurn: boolean;
  if (mine.length > opp.length) myTurn = true;
  else if (opp.length > mine.length) myTurn = false;
  else myTurn = rng.nextInt(2) === 0;

  let myNext = 0;
  let oppNext = 0;
  let steps = 0;

  while (mine.length > 0 && opp.length > 0 && steps < MAX_STEPS) {
    steps++;
    if (!anyCanAttack(mine) && !anyCanAttack(opp)) break;

    const atkBoard = myTurn ? mine : opp;
    const defBoard = myTurn ? opp : mine;
    const nextPtr = myTurn ? myNext : oppNext;

    const atkIdx = findAttacker(atkBoard, nextPtr);
    if (atkIdx < 0) {
      // 本方无人可攻，跳过回合
      myTurn = !myTurn;
      continue;
    }

    const attacker = atkBoard[atkIdx];
    const hits = attacker.megaWindfury ? 4 : attacker.windfury ? 2 : 1;
    for (let h = 0; h < hits; h++) {
      if (attacker.health <= 0) break;
      if (defBoard.length === 0) break;
      // 攻击者可能已不在（极端）；仍在同一数组引用上
      if (atkBoard.indexOf(attacker) < 0) break;
      const defIdx = pickTarget(defBoard, rng);
      const defender = defBoard[defIdx];
      // 顺劈取攻击瞬间目标两侧相邻（死亡挤位后按当前站位，与真实规则一致）
      const splash: Fighter[] = [];
      if (attacker.cleave) {
        if (defIdx > 0) splash.push(defBoard[defIdx - 1]);
        if (defIdx + 1 < defBoard.length) splash.push(defBoard[defIdx + 1]);
      }
      exchange(attacker, defender, splash);
      // 真实规则：阵亡随从即使复生也是新实体，不继续剩余连击
      const attackerDied = attacker.health <= 0;
      resolveDeaths(mine);
      resolveDeaths(opp);
      if (attackerDied) break;
    }

    // 推进攻击指针：攻击者仍在则指向其下一位；已死则停在原下标（后继左移顶上）
    const afterIdx = atkBoard.indexOf(attacker);
    const advance = afterIdx >= 0 ? afterIdx + 1 : atkIdx;
    if (myTurn) myNext = advance;
    else oppNext = advance;

    myTurn = !myTurn;
  }

  if (mine.length > 0 && opp.length === 0) {
    return { result: 1, dmgDealt: heroDmg(myTier, mine), dmgTaken: 0 };
  }
  if (opp.length > 0 && mine.length === 0) {
    return { result: -1, dmgDealt: 0, dmgTaken: heroDmg(oppTier, opp) };
  }
  return {
    result: 0,
    dmgDealt: 0,
    dmgTaken: 0,
    ...(steps >= MAX_STEPS && mine.length > 0 && opp.length > 0 ? { truncated: true } : {}),
  };
}

/**
 * 蒙特卡洛估算胜/平/负与平均英雄伤害。结果恒带 engine:'basic'（估算标记）。
 * @param iterations 缺省 2000（约 10ms 量级）；pro 引擎启用（占位模式）时缺省降为 500
 * @param seed 可选 LCG 种子，单测可注入
 */
export function simulateBattle(
  mine: SimMinion[],
  opp: SimMinion[],
  myTier: number,
  oppTier: number,
  iterations?: number,
  seed: number = DEFAULT_SEED,
  health: SimHealthContext = {},
): SimResult {
  const iters = Math.max(
    1,
    Math.min(
      MAX_SIM_ITERATIONS,
      (iterations ?? (placeholderMode ? PLACEHOLDER_ITERS : FULL_BASIC_ITERS)) | 0,
    ),
  );
  const baseMine = toFighters(mine);
  const baseOpp = toFighters(opp);
  const rng = new Lcg(seed);

  let win = 0;
  let tie = 0;
  let loss = 0;
  let unknown = 0;
  let dmgDealt = 0;
  let dmgTaken = 0;
  let minDmgDealt = Number.POSITIVE_INFINITY;
  let maxDmgDealt = 0;
  let minDmgTaken = Number.POSITIVE_INFINITY;
  let maxDmgTaken = 0;
  let lethalWin = 0;
  let lethalLoss = 0;
  const damageRulesKnown = health.damageCapKnown === true;
  const myHealthKnown =
    damageRulesKnown && Number.isFinite(health.myHealth) && Number(health.myHealth) > 0;
  const oppHealthKnown =
    damageRulesKnown && Number.isFinite(health.oppHealth) && Number(health.oppHealth) > 0;

  for (let i = 0; i < iters; i++) {
    // 每局用不同子种子，保持可复现序列
    const fightRng = new Lcg(rng.next());
    const o = fightOnce(baseMine, baseOpp, myTier, oppTier, fightRng);
    if (typeof health.damageCap === 'number') {
      if (o.result > 0) o.dmgDealt = Math.min(o.dmgDealt, health.damageCap);
      else if (o.result < 0) o.dmgTaken = Math.min(o.dmgTaken, health.damageCap);
    }
    if (o.truncated) unknown++;
    else if (o.result > 0) win++;
    else if (o.result < 0) loss++;
    else tie++;
    dmgDealt += o.dmgDealt;
    dmgTaken += o.dmgTaken;
    if (o.dmgDealt > 0) {
      minDmgDealt = Math.min(minDmgDealt, o.dmgDealt);
      maxDmgDealt = Math.max(maxDmgDealt, o.dmgDealt);
      if (oppHealthKnown && o.dmgDealt >= Number(health.oppHealth)) lethalWin++;
    }
    if (o.dmgTaken > 0) {
      minDmgTaken = Math.min(minDmgTaken, o.dmgTaken);
      maxDmgTaken = Math.max(maxDmgTaken, o.dmgTaken);
      if (myHealthKnown && o.dmgTaken >= Number(health.myHealth)) lethalLoss++;
    }
  }

  return {
    win,
    tie,
    loss,
    ...(unknown > 0 ? { unknown } : {}),
    // 与 Firestone SimulationResult 一致：伤害均值按获胜/失败分支分别计算
    avgDmgDealt: win > 0 ? dmgDealt / win : 0,
    avgDmgTaken: loss > 0 ? dmgTaken / loss : 0,
    minDmgDealt: Number.isFinite(minDmgDealt) ? minDmgDealt : 0,
    maxDmgDealt,
    minDmgTaken: Number.isFinite(minDmgTaken) ? minDmgTaken : 0,
    maxDmgTaken,
    ...(oppHealthKnown ? { lethalWin } : {}),
    ...(myHealthKnown ? { lethalLoss } : {}),
    iterations: iters,
    engine: 'basic',
  };
}
