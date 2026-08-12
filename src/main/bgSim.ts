/**
 * 战棋本地战斗模拟器（简化版 Bob's Buddy）。
 * 结果仅为「估算」，非完整规则复刻；UI 须标注估算。
 *
 * 【已实现 · 简化模型】
 * - 先手：随从多者先手；数量相同则随机
 * - 攻击者：自左向右轮转；0 攻跳过；风怒同一随从连打两次
 * - 目标：有嘲讽则只能随机打嘲讽，否则随机打任一
 * - 圣盾挡一次伤害（含剧毒），碎盾不扣血
 * - 剧毒：未被圣盾挡住且攻击力>0 时秒杀
 * - 复生：死亡后以 1 血复活一次，无圣盾
 * - 双方同时结算伤害，再处理死亡/复生；移除死者时保持相对顺序
 * - 英雄伤害（简化）：获胜方酒馆等级 + 存活随从酒馆等级之和
 *   （随从等级不可得时用 cost 兜底，见 Fighter.tier）
 *
 * 【明确不模拟】
 * - 亡语召唤 / 亡语效果、战吼、光环、英雄技能
 * - 磁力、额外攻击次数（超级风怒等）、免疫、潜行、复生带盾等
 * - 剧毒/毒性以外的特殊击杀、相邻受伤、过载类机制
 */

export interface SimMinion {
  cardId: string;
  atk: number;
  health: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  /**
   * 酒馆等级兜底：引擎用其估算英雄伤害。
   * 真实 techLevel 不可得时由调用方填入 cost。
   */
  cost?: number;
}

export interface SimResult {
  win: number;
  tie: number;
  loss: number;
  avgDmgDealt: number;
  avgDmgTaken: number;
  iterations: number;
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
  /** 返回 [0, n) */
  nextInt(n: number): number {
    if (n <= 1) return 0;
    return this.next() % n;
  }
}

interface Fighter {
  cardId: string;
  atk: number;
  health: number;
  taunt: boolean;
  divineShield: boolean;
  poisonous: boolean;
  windfury: boolean;
  /** 是否仍可触发复生 */
  rebornReady: boolean;
  /** 等级估算：优先 cost，至少 1 */
  tier: number;
}

const DEFAULT_ITERS = 2000;
const DEFAULT_SEED = 0x2f6e2b1;
/** 防止异常对局死循环 */
const MAX_STEPS = 400;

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
      windfury: !!m.windfury,
      rebornReady: !!m.reborn,
      tier: Math.max(1, (m.cost ?? 0) | 0) || 1,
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

/** 双方同时交换：用开战前的攻/毒/盾语义，再写回 */
function exchange(attacker: Fighter, defender: Fighter): void {
  // 复制开战快照字段，避免顺序依赖
  const aAtk = attacker.atk;
  const dAtk = defender.atk;
  const aPoison = attacker.poisonous;
  const dPoison = defender.poisonous;
  let aShield = attacker.divineShield;
  let dShield = defender.divineShield;
  let aHp = attacker.health;
  let dHp = defender.health;

  if (aAtk > 0) {
    if (dShield) dShield = false;
    else if (aPoison) dHp = 0;
    else dHp -= aAtk;
  }
  if (dAtk > 0) {
    if (aShield) aShield = false;
    else if (dPoison) aHp = 0;
    else aHp -= dAtk;
  }

  attacker.divineShield = aShield;
  defender.divineShield = dShield;
  attacker.health = aHp;
  defender.health = dHp;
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
    let nextPtr = myTurn ? myNext : oppNext;

    const atkIdx = findAttacker(atkBoard, nextPtr);
    if (atkIdx < 0) {
      // 本方无人可攻，跳过回合
      myTurn = !myTurn;
      continue;
    }

    const attacker = atkBoard[atkIdx];
    const hits = attacker.windfury ? 2 : 1;
    for (let h = 0; h < hits; h++) {
      if (attacker.health <= 0) break;
      if (defBoard.length === 0) break;
      // 攻击者可能已不在（极端）；仍在同一数组引用上
      if (atkBoard.indexOf(attacker) < 0) break;
      const defIdx = pickTarget(defBoard, rng);
      const defender = defBoard[defIdx];
      exchange(attacker, defender);
      resolveDeaths(mine);
      resolveDeaths(opp);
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
  return { result: 0, dmgDealt: 0, dmgTaken: 0 };
}

/**
 * 蒙特卡洛估算胜/平/负与平均英雄伤害。
 * @param iterations 默认 2000（约 10ms 量级）
 * @param seed 可选 LCG 种子，单测可注入
 */
export function simulateBattle(
  mine: SimMinion[],
  opp: SimMinion[],
  myTier: number,
  oppTier: number,
  iterations: number = DEFAULT_ITERS,
  seed: number = DEFAULT_SEED,
): SimResult {
  const iters = Math.max(1, iterations | 0);
  const baseMine = toFighters(mine);
  const baseOpp = toFighters(opp);
  const rng = new Lcg(seed);

  let win = 0;
  let tie = 0;
  let loss = 0;
  let dmgDealt = 0;
  let dmgTaken = 0;

  for (let i = 0; i < iters; i++) {
    // 每局用不同子种子，保持可复现序列
    const fightRng = new Lcg(rng.next());
    const o = fightOnce(baseMine, baseOpp, myTier, oppTier, fightRng);
    if (o.result > 0) win++;
    else if (o.result < 0) loss++;
    else tie++;
    dmgDealt += o.dmgDealt;
    dmgTaken += o.dmgTaken;
  }

  return {
    win,
    tie,
    loss,
    avgDmgDealt: dmgDealt / iters,
    avgDmgTaken: dmgTaken / iters,
    iterations: iters,
  };
}
