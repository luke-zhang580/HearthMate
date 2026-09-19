import test from 'node:test';
import assert from 'node:assert/strict';
import { applyBestMineOrder } from '../../shared/bgSimPayload.js';
import { runBgManualSim, type BgManualSimDeps } from '../bgManualSim';
import {
  FULL_BASIC_ITERS,
  setBgSimPlaceholderMode,
  simulateBattle,
  type SimResult,
} from '../bgSim';
import type { SimProContext } from '../bgSimPro';
import { parseSimBattlePayload } from '../bgSimSanitize';

const MINE = [
  { cardId: 'A', atk: 1, health: 1 },
  { cardId: 'B', atk: 10, health: 10 },
];
const OPP = [{ cardId: 'X', atk: 1, health: 1 }];

function proResult(win: number, iterations = 100): SimResult {
  return {
    win,
    tie: 0,
    loss: iterations - win,
    avgDmgDealt: 5,
    avgDmgTaken: 0,
    iterations,
    engine: 'pro',
  };
}

function deps(over: Partial<BgManualSimDeps> = {}): BgManualSimDeps {
  return {
    liveBlockReason: () => undefined,
    liveExtras: () => ({}),
    pro: async () => null,
    ...over,
  };
}

test('runBgManualSim：IPC 层 fail-close——名单外异常 / 对局原因 / 异常+超级风怒显式拒绝（B-13）', async () => {
  const rejected = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, anomalies: ['BG27_Anomaly_000'] }),
    deps({ pro: async () => proResult(100) }),
  );
  assert.deepEqual(rejected, { ok: false, error: 'unsupported:anomaly' });
  for (const live of ['duo', 'trinket', 'dark-gift', 'anomaly'] as const) {
    const r = await runBgManualSim(
      parseSimBattlePayload({ mine: MINE, opp: OPP }),
      deps({ liveBlockReason: () => live, pro: async () => proResult(100) }),
    );
    assert.deepEqual(r, { ok: false, error: `unsupported:${live}` }, `对局原因 ${live} 必须拒绝`);
  }
  const mega = await runBgManualSim(
    parseSimBattlePayload({
      mine: [{ cardId: 'A', atk: 1, health: 1, megaWindfury: true }],
      opp: OPP,
      anomalies: ['BG27_Anomaly_802'],
    }),
    deps(),
  );
  assert.deepEqual(mega, { ok: false, error: 'unsupported:mega-windfury' });
  // 对照：无异常时超级风怒盘面仍可回退 basic（引擎能建模 4 次攻击）
  const plain = await runBgManualSim(
    parseSimBattlePayload({
      mine: [{ cardId: 'A', atk: 1, health: 1, megaWindfury: true }],
      opp: OPP,
    }),
    deps(),
  );
  assert.ok(plain && 'win' in plain && plain.engine === 'basic');
});

test('runBgManualSim：pro 失败时 basic 回退跑满 FULL_BASIC_ITERS 并标 proFallback（B-01）', async () => {
  const seen: (number | undefined)[] = [];
  const basic: typeof simulateBattle = (mine, opp, myTier, oppTier, iterations, seed, health) => {
    seen.push(iterations);
    return simulateBattle(mine, opp, myTier, oppTier, iterations, seed, health);
  };
  setBgSimPlaceholderMode(true);
  try {
    const r = await runBgManualSim(
      parseSimBattlePayload({ mine: MINE, opp: OPP }),
      deps({ basic }),
    );
    assert.ok(r && 'win' in r);
    assert.equal(r.engine, 'basic');
    assert.equal(r.proFallback, true, '回退结果必须标注');
    assert.deepEqual(seen, [FULL_BASIC_ITERS], 'payload 无 iterations 时不得落到 500 次占位档');
    assert.equal(r.damageCapUnknown, true, '无回合 / 存活数上下文 → 伤害未封顶标注（B-08）');
  } finally {
    setBgSimPlaceholderMode(false);
  }
  const explicit = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, iterations: 123 }),
    deps({ basic }),
  );
  assert.ok(explicit && 'win' in explicit);
  assert.equal(seen.at(-1), 123, '显式 iterations 原样生效');
  const capped = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, currentTurn: 6, numberOfPlayersAlive: 7 }),
    deps({ basic }),
  );
  assert.ok(capped && 'win' in capped);
  assert.equal(capped.damageCapUnknown, undefined, '上下文齐全时无标注');
});

test('runBgManualSim：pro 成功时不标 proFallback；extras 由快照补齐、显式入参优先（B-02）', async () => {
  const seenCtx: SimProContext[] = [];
  const d = deps({
    pro: async (_m, _o, ctx) => {
      seenCtx.push(ctx);
      return proResult(90);
    },
    liveExtras: (myHero, oppHero) => ({
      myExtras: { heroPower: { cardId: `HP_${myHero ?? 'me'}`, used: false } },
      oppExtras: { heroPower: { cardId: `HP_${oppHero ?? 'opp'}`, used: true } },
    }),
  });
  const r = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, myHero: 'H1', oppHero: 'H2' }),
    d,
  );
  assert.ok(r && 'win' in r);
  assert.equal(r.engine, 'pro');
  assert.equal(r.proFallback, undefined);
  assert.equal(seenCtx[0]?.myExtras?.heroPower?.cardId, 'HP_H1', '主进程按快照补齐我方技能');
  assert.equal(seenCtx[0]?.oppExtras?.heroPower?.cardId, 'HP_H2');
  assert.equal(seenCtx[0]?.oppExtras?.heroPower?.used, true);
  await runBgManualSim(
    parseSimBattlePayload({
      mine: MINE,
      opp: OPP,
      myExtras: {
        heroPower: { cardId: 'HP_EXPLICIT', used: true },
        hand: [{ cardId: 'H', atk: 2, health: 2 }],
      },
    }),
    d,
  );
  assert.equal(seenCtx[1]?.myExtras?.heroPower?.cardId, 'HP_EXPLICIT', '显式入参优先于快照');
  assert.equal(seenCtx[1]?.myExtras?.hand?.length, 1);
  assert.equal(seenCtx[1]?.oppExtras?.heroPower?.cardId, 'HP_opp', '未显式给的一侧仍按快照补');
});

test('runBgManualSim：最佳站位由 pro 复评 top-3 定胜负，而非 basic 低迭代榜首（B-09）', async () => {
  const proCalls: string[] = [];
  const r = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, searchBest: true }),
    deps({
      pro: async (mine) => {
        const key = mine.map((m) => m.cardId).join('');
        proCalls.push(key);
        // basic 会更偏好 B 在前（10/10 先手吃掉 1/1）；pro 反其道而行，证明胜负由 pro 决定
        return proResult(key === 'AB' ? 95 : 20);
      },
    }),
  );
  assert.ok(r && 'win' in r);
  assert.equal(r.engine, 'pro');
  assert.deepEqual(r.bestMine, [0, 1], '最终站位取 pro 复评最高者（原输入下标）');
  assert.equal(r.win, 95);
  assert.ok(proCalls.length >= 2 && proCalls.length <= 3, `复评 top-K：${proCalls.join(',')}`);
  assert.ok(new Set(proCalls).size === proCalls.length, '候选互不重复');
});

test('runBgManualSim：最佳站位 pro 首次超时即停止复评并回退 basic（带 bestMine + proFallback）', async () => {
  let calls = 0;
  const r = await runBgManualSim(
    parseSimBattlePayload({ mine: MINE, opp: OPP, searchBest: true }),
    deps({
      pro: async () => {
        calls++;
        return null;
      },
    }),
  );
  assert.equal(calls, 1, '首次超时后不再逐个复评（用户等待不叠加）');
  assert.ok(r && 'win' in r);
  assert.equal(r.engine, 'basic');
  assert.equal(r.proFallback, true);
  assert.equal(r.bestMine?.length, 2);
  // 异常局：pro 全失败时不得回退 basic
  const anomaly = await runBgManualSim(
    parseSimBattlePayload({
      mine: MINE,
      opp: OPP,
      searchBest: true,
      anomalies: ['BG27_Anomaly_802'],
    }),
    deps(),
  );
  assert.equal(anomaly, null);
});

test('R05：最佳站位回包是原输入下标，应用后只改顺序不改实例字段', async () => {
  const mine = [
    { cardId: 'A', atk: 3, health: 3, divineShield: true },
    { cardId: 'A', atk: 8, health: 8 },
    { cardId: 'A', atk: 3, health: 3, divineShield: true },
  ];
  const basic: typeof simulateBattle = (board) => ({
    win: board[0]?.atk === 8 ? 80 : 20,
    tie: 0,
    loss: board[0]?.atk === 8 ? 20 : 80,
    avgDmgDealt: 0,
    avgDmgTaken: 0,
    iterations: 80,
    engine: 'basic',
  });
  const r = await runBgManualSim(
    parseSimBattlePayload({ mine, opp: OPP, searchBest: true }),
    deps({
      basic,
      pro: async (board) => proResult(board[0]?.atk === 8 ? 90 : 10),
    }),
  );
  assert.ok(r && 'win' in r);
  assert.ok(r.bestMine);
  assert.equal(r.bestMine![0], 1, '8/8 实例必须排到首位');
  assert.deepEqual(
    [...r.bestMine!].sort((a, b) => a - b),
    [0, 1, 2],
  );
  const applied = applyBestMineOrder(mine, r.bestMine);
  assert.ok(applied);
  assert.equal(applied[0], mine[1]);
  assert.equal(applied[0]?.divineShield, undefined);
  assert.equal(applied[0]?.atk, 8);
  for (const card of applied.slice(1)) {
    assert.equal(card.atk, 3);
    assert.equal(card.divineShield, true);
  }
});
