import test from 'node:test';
import assert from 'node:assert/strict';
import {
  getBgDamageCap,
  Lcg,
  MAX_SIM_ITERATIONS,
  setBgSimPlaceholderMode,
  simResultHasSamples,
  simSummaryUsable,
  simulateBattle,
  summarizeSimResult,
  type SimMinion,
  type SimResult,
} from '../bgSim';
import {
  BG_SIM_CARDS_REFRESH_RETRY_MS,
  BG_SIM_CARDS_TTL_MS,
  bgSimCardsNeedRefresh,
} from '../bgSimCards';

const SEED = 42;

function m(partial: Partial<SimMinion> & Pick<SimMinion, 'atk' | 'health'>): SimMinion {
  return { cardId: partial.cardId ?? 'X', ...partial };
}

test('bgSim: 1v1 剧毒必胜（固定种子）', () => {
  // 对手 0 攻：避免同时结算时双方互换打死导致平局
  const mine = [m({ cardId: 'POISON', atk: 1, health: 5, poisonous: true })];
  const opp = [m({ cardId: 'FAT', atk: 0, health: 50 })];
  const r = simulateBattle(mine, opp, 1, 1, 200, SEED);
  assert.equal(r.iterations, 200);
  assert.equal(r.win, 200);
  assert.equal(r.tie, 0);
  assert.equal(r.loss, 0);
  assert.ok(r.avgDmgDealt > 0);
});

test('bgSim: 有嘲讽时只能打嘲讽（打错则可能偷鸡）', () => {
  // 我方 1/1；对手 0 攻 100 血嘲讽 + 10 攻 1 血非嘲讽。
  // 正确嘲讽规则：必打嘲讽 → 非嘲讽存活并反击杀死我方 → 全负。
  const mine = [m({ cardId: 'WEAK', atk: 1, health: 1 })];
  const opp = [
    m({ cardId: 'TAUNT', atk: 0, health: 100, taunt: true }),
    m({ cardId: 'KILLER', atk: 10, health: 1 }),
  ];
  const r = simulateBattle(mine, opp, 1, 1, 500, SEED);
  assert.equal(r.win, 0);
  assert.equal(r.tie, 0);
  assert.equal(r.loss, 500);
});

test('bgSim: 圣盾挡住剧毒一次', () => {
  // 双方各一；剧毒打圣盾：盾碎、不秒杀，随后圣盾方反击可杀死 1 血剧毒。
  const mine = [m({ cardId: 'P', atk: 5, health: 1, poisonous: true })];
  const opp = [m({ cardId: 'S', atk: 5, health: 3, divineShield: true })];
  const r = simulateBattle(mine, opp, 1, 1, 300, SEED);
  // 若剧毒无视圣盾则我方必胜；挡一次后圣盾方存活并可能获胜
  assert.equal(r.win, 0);
  assert.ok(r.loss + r.tie === 300);
  assert.ok(r.loss > 0);
});

test('bgSim: 复生以 1 血复活一次', () => {
  // 我方 10/10；对手 1/1 复生。需打两次才清场。
  const mine = [m({ cardId: 'BIG', atk: 10, health: 10 })];
  const opp = [m({ cardId: 'RB', atk: 0, health: 1, reborn: true })];
  const r = simulateBattle(mine, opp, 2, 1, 100, SEED);
  assert.equal(r.win, 100);
  // 存活我方 + 我方酒馆等级 → 伤害 > 酒馆等级本身
  assert.ok(r.avgDmgDealt >= 2);
});

test('bgSim: 风怒连续攻击两次', () => {
  // 风怒 1/5 打两个 0 攻 1 血：一回合清掉两只 → 必胜。
  // 若无风怒，打完一只后对手无攻，需下一轮再打，仍可能胜，但用「两只都有嘲讽且我方只有 1 血」区分：
  // 我方风怒 1/1 vs 两只 1 攻 1 血：第一次换血后我方死（无风怒）；有风怒则先手连打两下可能清场。
  const mine = [m({ cardId: 'WF', atk: 1, health: 1, windfury: true })];
  const opp = [m({ cardId: 'A', atk: 0, health: 1 }), m({ cardId: 'B', atk: 0, health: 1 })];
  // 随从少的一方后手；对手 2 只先手但 0 攻跳过 → 我方风怒连打两次清场
  const r = simulateBattle(mine, opp, 1, 1, 200, SEED);
  assert.equal(r.win, 200);
  assert.equal(r.loss, 0);
});

test('bgSim: VENOMOUS 只消费一次，不能按永久 POISONOUS 连杀', () => {
  const board = (keyword: Partial<SimMinion>) => [
    m({ cardId: 'TOXIC_WF', atk: 1, health: 10, windfury: true, ...keyword }),
    m({ cardId: 'FILLER_A', atk: 0, health: 1 }),
    m({ cardId: 'FILLER_B', atk: 0, health: 1 }),
  ];
  const opp = [
    m({ cardId: 'WALL_A', atk: 0, health: 100_000, taunt: true }),
    m({ cardId: 'WALL_B', atk: 0, health: 100_000, taunt: true }),
  ];
  const venomous = simulateBattle(board({ venomous: true }), opp, 1, 1, 50, SEED);
  assert.equal(venomous.win, 0, '首次穿盾伤害后毒性应失效，第二个高血目标不能被秒杀');
  assert.equal(venomous.loss, 0);
  assert.equal((venomous.unknown ?? 0) + venomous.tie, 50, '打不完大体格记平或截断，不得记胜');

  const poisonous = simulateBattle(board({ poisonous: true }), opp, 1, 1, 50, SEED);
  assert.equal(poisonous.win, 50, '永久剧毒的两次风怒仍可分别摧毁目标');
});

test('bgSim: 双方空场为平局；多随从方先手可验证', () => {
  const empty = simulateBattle([], [], 3, 3, 50, SEED);
  assert.equal(empty.win, 0);
  assert.equal(empty.loss, 0);
  assert.equal(empty.tie, 50);
  assert.equal(empty.avgDmgDealt, 0);
  assert.equal(empty.avgDmgTaken, 0);

  // 我方 2 只 0 攻、对手 1 只 0 攻 → 无人无法攻击 → 平局
  const noAtk = simulateBattle(
    [m({ atk: 0, health: 2 }), m({ atk: 0, health: 2 })],
    [m({ atk: 0, health: 2 })],
    1,
    1,
    80,
    SEED,
  );
  assert.equal(noAtk.tie, 80);
});

test('bgSim: 默认 iterations=2000 且结果可复现', () => {
  const mine = [m({ atk: 3, health: 3 }), m({ atk: 2, health: 4 })];
  const opp = [m({ atk: 4, health: 2 }), m({ atk: 1, health: 5, taunt: true })];
  const a = simulateBattle(mine, opp, 3, 2, undefined, SEED);
  const b = simulateBattle(mine, opp, 3, 2, undefined, SEED);
  assert.equal(a.iterations, 2000);
  assert.deepEqual(
    {
      win: a.win,
      tie: a.tie,
      loss: a.loss,
      avgDmgDealt: a.avgDmgDealt,
      avgDmgTaken: a.avgDmgTaken,
    },
    {
      win: b.win,
      tie: b.tie,
      loss: b.loss,
      avgDmgDealt: b.avgDmgDealt,
      avgDmgTaken: b.avgDmgTaken,
    },
  );
  assert.equal(a.win + a.tie + a.loss, 2000);
});

test('bgSim: 超级风怒一轮攻击 4 次（普通风怒打不完）', () => {
  // 我方带 4 个 0 攻白板保证先手且攻击指针从超风怒随从开始；
  // 对手 3 嘲讽 + 1 打手：只有 4 连击能在对手行动前清场（第 4 刀吃反击）。
  const mkMine = (kw: Partial<SimMinion>) => [
    m({ cardId: 'WF', atk: 1, health: 1, ...kw }),
    m({ cardId: 'F1', atk: 0, health: 1 }),
    m({ cardId: 'F2', atk: 0, health: 1 }),
    m({ cardId: 'F3', atk: 0, health: 1 }),
    m({ cardId: 'F4', atk: 0, health: 1 }),
  ];
  const opp = [
    m({ cardId: 'T1', atk: 0, health: 1, taunt: true }),
    m({ cardId: 'T2', atk: 0, health: 1, taunt: true }),
    m({ cardId: 'T3', atk: 0, health: 1, taunt: true }),
    m({ cardId: 'K', atk: 2, health: 1 }),
  ];
  const mega = simulateBattle(mkMine({ megaWindfury: true }), opp, 1, 1, 200, SEED);
  assert.equal(mega.win, 200, '4 连击一回合内清场必胜');
  // 普通风怒只打 2 次：对手打手先动，存在非全胜分支
  const wf = simulateBattle(mkMine({ windfury: true }), opp, 1, 1, 200, SEED);
  assert.ok(wf.win < 200, `风怒 2 次不应全胜: W${wf.win}`);
  assert.equal(wf.win + wf.tie + wf.loss, 200);
});

test('bgSim: 顺劈溅射目标相邻随从', () => {
  const mkMine = (cleave: boolean) => [
    m({ cardId: 'CLV', atk: 2, health: 1, cleave }),
    m({ cardId: 'F1', atk: 0, health: 1 }),
    m({ cardId: 'F2', atk: 0, health: 1 }),
  ];
  const opp = [
    m({ cardId: 'TA', atk: 3, health: 2, taunt: true }),
    m({ cardId: 'TB', atk: 3, health: 2, taunt: true }),
  ];
  // 顺劈：一刀连带溅死相邻嘲讽 → 清场必胜
  const withCleave = simulateBattle(mkMine(true), opp, 1, 1, 200, SEED);
  assert.equal(withCleave.win, 200);
  // 无顺劈：只换掉一只，剩余 3/2 屠光我方 0 攻白板 → 必败
  const noCleave = simulateBattle(mkMine(false), opp, 1, 1, 200, SEED);
  assert.equal(noCleave.loss, 200);
});

test('bgSim: 英雄伤害的随从等级优先 techLevel，缺失退回 cost', () => {
  const opp = [m({ cardId: 'LO', atk: 0, health: 1 })];
  const withTech = simulateBattle(
    [m({ cardId: 'HI', atk: 5, health: 5, cost: 6, techLevel: 2 })],
    opp,
    3,
    1,
    100,
    SEED,
  );
  assert.equal(withTech.win, 100);
  // 英雄伤害 = 我方酒馆 3 + 存活随从 techLevel 2（而非 cost 6）
  assert.equal(withTech.avgDmgDealt, 5);

  const fallback = simulateBattle(
    [m({ cardId: 'HI', atk: 5, health: 5, cost: 6 })],
    opp,
    3,
    1,
    100,
    SEED,
  );
  assert.equal(fallback.avgDmgDealt, 9, '无 techLevel 时仍退回 cost 兜底');
});

test('bgSim: 伤害范围与致死率只在真实生命已知时输出', () => {
  const mine = [m({ cardId: 'WINNER', atk: 5, health: 5, techLevel: 1 })];
  const opp = [m({ cardId: 'ZERO', atk: 0, health: 1, techLevel: 1 })];
  const r = simulateBattle(mine, opp, 2, 1, 100, SEED, {
    myHealth: 10,
    oppHealth: 3,
    damageCapKnown: true,
    damageCap: null,
  });
  assert.equal(r.win, 100);
  assert.equal(r.minDmgDealt, 3);
  assert.equal(r.maxDmgDealt, 3);
  assert.equal(r.lethalWin, 100, '伤害 3 对有效生命 3 应为必杀');
  assert.equal(r.lethalLoss, 0);

  const summary = summarizeSimResult(r, { mine: true, opp: true });
  assert.equal(summary.iterations, undefined, 'basic 标题不展示迭代数，不扩大既有 VM');
  assert.equal(
    summarizeSimResult({ ...r, engine: 'pro' }, { mine: true, opp: true }).iterations,
    100,
    'pro 摘要必须把实际完成迭代数带给 Electron 渲染层',
  );
  assert.equal(summary.lethalFor, 100);
  assert.equal(summary.lethalAgainst, 0);
  assert.equal(summary.avgDamageDealt, 3);
  assert.equal(summary.minDamageDealt, 3);
  assert.equal(summary.maxDamageDealt, 3);

  const unknown = simulateBattle(mine, opp, 2, 1, 20, SEED);
  const unknownSummary = summarizeSimResult(unknown);
  assert.equal(unknownSummary.lethalFor, undefined, '生命未知时不得按默认生命展示伪致死率');
  assert.equal(unknownSummary.lethalAgainst, undefined);
});

test('bgSim: 伤害上限参与区间与致死判定', () => {
  assert.equal(getBgDamageCap(2, 8), 5);
  assert.equal(getBgDamageCap(5, 8), 10);
  assert.equal(getBgDamageCap(9, 8), 15);
  assert.equal(getBgDamageCap(9, 4), null);
  assert.equal(getBgDamageCap(undefined, 8), undefined);

  const r = simulateBattle(
    [m({ cardId: 'BIG', atk: 10, health: 10, techLevel: 6 })],
    [m({ cardId: 'ZERO', atk: 0, health: 1 })],
    6,
    1,
    20,
    SEED,
    { oppHealth: 6, damageCapKnown: true, damageCap: 5 },
  );
  assert.equal(r.minDmgDealt, 5);
  assert.equal(r.maxDmgDealt, 5);
  assert.equal(r.lethalWin, 0, '裸伤害超过生命但封顶后不足时不得报致死');
});

test('bgSim: 达到步数上限的样本标为未判定，不伪报平局', () => {
  const result = simulateBattle(
    [m({ cardId: 'A', atk: 1, health: 100_000 })],
    [m({ cardId: 'B', atk: 1, health: 100_000 })],
    1,
    1,
    1,
  );
  assert.equal(result.tie, 0);
  assert.equal(result.unknown, 1);
  assert.equal(summarizeSimResult(result).unknown, 100);
});

test('bgSim: 结果带 engine=basic 标记；占位模式仅降低缺省迭代', () => {
  const mine = [m({ atk: 1, health: 1 })];
  const opp = [m({ atk: 1, health: 1 })];
  assert.equal(simulateBattle(mine, opp, 1, 1, 50, SEED).engine, 'basic');
  try {
    setBgSimPlaceholderMode(true);
    const placeholder = simulateBattle(mine, opp, 1, 1, undefined, SEED);
    assert.equal(placeholder.iterations, 500, 'pro 可用时缺省迭代降为占位档');
    assert.equal(placeholder.engine, 'basic');
    const explicit = simulateBattle(mine, opp, 1, 1, 123, SEED);
    assert.equal(explicit.iterations, 123, '显式 iterations 不受占位模式影响');
  } finally {
    setBgSimPlaceholderMode(false);
  }
  assert.equal(simulateBattle(mine, opp, 1, 1, undefined, SEED).iterations, 2000, '关闭后恢复缺省');
  assert.equal(
    simulateBattle(mine, opp, 1, 1, MAX_SIM_ITERATIONS * 10, SEED).iterations,
    MAX_SIM_ITERATIONS,
    '引擎入口自身必须限制迭代数',
  );
});

test('summarizeSimResult: 极小非零概率保留 0.01% 精度且总和保持 100%', () => {
  const summary = summarizeSimResult(
    {
      win: 1999,
      tie: 1,
      loss: 0,
      avgDmgDealt: 1,
      avgDmgTaken: 0,
      lethalWin: 1,
      lethalLoss: 1999,
      iterations: 2000,
      engine: 'pro',
    },
    { mine: true, opp: true },
  );
  assert.equal(summary.win, 99.95);
  assert.equal(summary.tie, 0.05);
  assert.equal(summary.loss, 0);
  assert.equal(summary.win + summary.tie + summary.loss, 100);
  assert.equal(summary.lethalFor, 0.05);
  assert.equal(summary.lethalAgainst, 99.95);
});

test('Lcg.nextInt: 拒绝采样锁算法——与参考实现逐值一致、范围合法、同种子可复现', () => {
  // 参考实现：文档化的拒绝采样算法（丢弃最后一个不完整分段再取模）。
  // 用并行 Lcg 复算，锁死 nextInt 的具体算法而不只是分布性质。
  const reference = (seedState: Lcg, n: number): number => {
    if (n <= 1) return 0;
    const limit = 4294967296 - (4294967296 % n);
    let v = seedState.next();
    while (v >= limit) v = seedState.next();
    return v % n;
  };
  for (const n of [2, 3, 5, 7, 13]) {
    const actual = new Lcg(SEED);
    const expected = new Lcg(SEED);
    for (let i = 0; i < 2000; i++) {
      const value = actual.nextInt(n);
      assert.equal(value, reference(expected, n));
      assert.ok(value >= 0 && value < n, `nextInt(${n}) 必须落在 [0, ${n})`);
    }
  }
  // n<=1 恒 0；同种子两次跑出完全相同序列（模拟可复现性依赖这一点）
  assert.equal(new Lcg(SEED).nextInt(1), 0);
  assert.equal(new Lcg(SEED).nextInt(0), 0);
  const a = new Lcg(123);
  const b = new Lcg(123);
  for (let i = 0; i < 500; i++) assert.equal(a.nextInt(7), b.nextInt(7));
});

test('Lcg.nextInt: 大样本分布无系统性偏差（各桶接近等概率）', () => {
  const n = 6;
  const draws = 60_000;
  const buckets = Array(n).fill(0) as number[];
  const rng = new Lcg(SEED);
  for (let i = 0; i < draws; i++) buckets[rng.nextInt(n)]++;
  const expected = draws / n;
  for (let i = 0; i < n; i++) {
    // ±4%：远宽于随机波动（σ≈91），但足以在算法回退成裸取模且引入
    // 可观测偏差时报警（回归哨兵，非统计学检验）
    assert.ok(
      Math.abs(buckets[i] - expected) < expected * 0.04,
      `bucket ${i} = ${buckets[i]}，偏离等概率期望 ${expected} 超过 4%`,
    );
  }
});

test('B-01 / B-08：summarizeSimResult 标注 proFallback 与 damageCapUnknown', () => {
  const r = simulateBattle([m({ atk: 3, health: 3 })], [m({ atk: 1, health: 1 })], 1, 1, 50, SEED);
  assert.equal(summarizeSimResult(r).proFallback, undefined);
  assert.equal(summarizeSimResult(r).damageCapUnknown, undefined, '未声明口径时不乱标');
  const flagged = summarizeSimResult(
    r,
    { mine: false, opp: false },
    { damageCapKnown: false, proFallback: true },
  );
  assert.equal(flagged.proFallback, true);
  assert.equal(flagged.damageCapUnknown, true);
  const known = summarizeSimResult(r, { mine: false, opp: false }, { damageCapKnown: true });
  assert.equal(known.damageCapUnknown, undefined);
});

test('B-18：攻击结算——毒性首次穿盾后消费、圣盾挡毒、反击照常（exchange 无快照仍等价）', () => {
  // 我方 1/1 毒性 vs 对手 5/5 圣盾：第一击碎盾（不算穿盾，毒性保留），反击致死
  const r = simulateBattle(
    [m({ atk: 1, health: 1, venomous: true })],
    [m({ atk: 5, health: 5, divineShield: true })],
    1,
    1,
    20,
    SEED,
  );
  assert.equal(r.loss, 20);
  // 我方 1/10 毒性 vs 对手 5/5 无盾：首击秒杀，反击同时结算（我方掉 5 血仍存活）
  const r2 = simulateBattle(
    [m({ atk: 1, health: 10, venomous: true })],
    [m({ atk: 5, health: 5 })],
    1,
    1,
    20,
    SEED,
  );
  assert.equal(r2.win, 20);
});

test('P2-37 summarizeSimResult：零样本不得编出 25/25/25，返回显式无数据态', () => {
  // bgSimPro.worker.toSimResult 在 won+tied+lost===0 时把 iterations 回退成 numberOfSimulations，
  // 正好构造出「分母非零、计数全 0」的输入；旧实现的最大余数补齐会退化成四路平分。
  const zero: SimResult = {
    win: 0,
    tie: 0,
    loss: 0,
    avgDmgDealt: 0,
    avgDmgTaken: 0,
    iterations: 2000,
    engine: 'pro',
  };
  assert.equal(simResultHasSamples(zero), false);
  const summary = summarizeSimResult(zero);
  assert.equal(summary.noData, true, '必须显式标注无数据');
  assert.deepEqual(
    [summary.win, summary.tie, summary.loss],
    [0, 0, 0],
    '不得编出 25/25/25 这样既非真实又不自洽（合计 75%）的概率',
  );
  assert.equal(summary.unknown, undefined);
  assert.equal(summary.engine, 'pro');
  assert.equal(simSummaryUsable(summary), false, '调用方据此走回退 / 隐藏通道');
  assert.equal(simSummaryUsable(null), false);
  // unknown 单路有样本时仍按原口径出 100%
  const unknownOnly: SimResult = { ...zero, unknown: 2000 };
  assert.equal(simResultHasSamples(unknownOnly), true);
  const ok = summarizeSimResult(unknownOnly);
  assert.equal(ok.noData, undefined);
  assert.equal(ok.unknown, 100);
  assert.equal(simSummaryUsable(ok), true);
  // 标注仍随零样本一起带出，便于 UI 说明原因
  const flagged = summarizeSimResult(zero, { mine: false, opp: false }, { proFallback: true });
  assert.equal(flagged.noData, true);
  assert.equal(flagged.proFallback, true);
});

test('A09：bgSimCardsNeedRefresh 覆盖 TTL / stale / 再试窗口', () => {
  const now = 1_000_000;
  assert.equal(
    bgSimCardsNeedRefresh({
      hasCards: false,
      fetchedAt: now,
      stale: false,
      lastAttempt: now,
      now,
    }),
    true,
  );
  assert.equal(
    bgSimCardsNeedRefresh({
      hasCards: true,
      fetchedAt: now - 60_000,
      stale: false,
      lastAttempt: now,
      now,
    }),
    false,
    'TTL 内且未陈旧则复用',
  );
  assert.equal(
    bgSimCardsNeedRefresh({
      hasCards: true,
      fetchedAt: now - BG_SIM_CARDS_TTL_MS - 1,
      stale: false,
      lastAttempt: now,
      now,
    }),
    false,
    '刚失败过不得立刻再打网络',
  );
  assert.equal(
    bgSimCardsNeedRefresh({
      hasCards: true,
      fetchedAt: now - BG_SIM_CARDS_TTL_MS - 1,
      stale: false,
      lastAttempt: now - BG_SIM_CARDS_REFRESH_RETRY_MS,
      now,
    }),
    true,
  );
  assert.equal(
    bgSimCardsNeedRefresh({
      hasCards: true,
      fetchedAt: now - 1000,
      stale: true,
      lastAttempt: now - BG_SIM_CARDS_REFRESH_RETRY_MS,
      now,
    }),
    true,
    '陈旧缓存到期后应再试刷新',
  );
});

test('A09：summarizeSimResult 透出 cardsStale / cardsFetchedAt', () => {
  const stale: SimResult = {
    win: 10,
    tie: 0,
    loss: 0,
    avgDmgDealt: 1,
    avgDmgTaken: 0,
    iterations: 10,
    engine: 'pro',
    cardsFetchedAt: 123,
    cardsStale: true,
  };
  const summary = summarizeSimResult(stale);
  assert.equal(summary.cardsStale, true);
  assert.equal(summary.cardsFetchedAt, 123);
});
