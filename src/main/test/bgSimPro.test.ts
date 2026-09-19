import test from 'node:test';
import type { TestContext } from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  BG_SIM_CANCEL_CHECK_ITERS,
  BG_SIM_PRO_SUPPORTED_ANOMALIES,
  BG_SIM_PRO_TIMEOUT_MS,
  DEFAULT_JOB_TIMEOUT_MS,
  buildBattleInfo,
  debugBgSimProState,
  ensureBgSimProCards,
  isBgSimProSupportedAnomaly,
  setBgSimProCacheDir,
  setBgSimProEnabled,
  prewarmBgSimPro,
  setBgSimProJobTimeoutMs,
  shutdownBgSimPro,
  simMinionToBoardEntity,
  simulateBattlePro,
  simulateBattleProRaced,
} from '../bgSimPro';
import { simulateBattle, type SimMinion } from '../bgSim';
import { bgEngineCardsKnown, bgEngineKnowsCard, setBgEngineCardIds } from '../bgEngineCards';

function m(partial: Partial<SimMinion> & Pick<SimMinion, 'atk' | 'health' | 'cardId'>): SimMinion {
  return { ...partial };
}

const FIXTURE_BIG = 'HM_TEST_BIG';
const FIXTURE_SMALL = 'HM_TEST_SMALL';
const FIXTURE_HERO_A = 'HM_TEST_HERO_A';
const FIXTURE_HERO_B = 'HM_TEST_HERO_B';

function fixtureCard(id: string, dbfId: number, type: 'MINION' | 'HERO', techLevel = 1) {
  return {
    id,
    dbfId,
    name: id,
    set: 'Battlegrounds',
    playerClass: 'NEUTRAL',
    cardClass: 'NEUTRAL',
    text: '',
    collectionText: '',
    flavor: '',
    type,
    mechanics: [],
    races: [],
    techLevel,
    isBaconPool: type === 'MINION',
    premium: false,
    collectible: false,
    mercenary: false,
    mercenaryRole: '',
    mercenaryAbility: false,
    mercenaryPassiveAbility: false,
    mercenaryEquipment: false,
    mercenaryTreasure: false,
    mercenaryAbilityCooldown: 0,
    otherTags: [],
  };
}

/**
 * Worker 只要命中此缓存就不会调用 reference-data CDN。测试使用无技能的合成卡，
 * 验证真实 worker/官方引擎链路，同时不受卡牌版本和外网状态影响。
 */
function configureOfflineCards(t: TestContext): void {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-bgsimpro-fixture-'));
  const cards = [
    fixtureCard(FIXTURE_BIG, 9_900_001, 'MINION', 2),
    fixtureCard(FIXTURE_SMALL, 9_900_002, 'MINION', 1),
    fixtureCard(FIXTURE_HERO_A, 9_900_003, 'HERO'),
    fixtureCard(FIXTURE_HERO_B, 9_900_004, 'HERO'),
  ];
  fs.writeFileSync(
    path.join(cacheDir, 'firestone-cards-enUS.json'),
    JSON.stringify({ version: 1, fetchedAt: Date.now(), cards }),
    'utf8',
  );
  setBgSimProCacheDir(cacheDir);
  t.after(async () => {
    try {
      await shutdownBgSimPro();
    } finally {
      setBgSimProJobTimeoutMs(90_000);
      setBgSimProEnabled(false);
      fs.rmSync(cacheDir, { recursive: true, force: true });
    }
  });
}

test('bgSimPro: SimMinion → BoardEntity 字段对齐', () => {
  const entity = simMinionToBoardEntity(
    m({
      cardId: 'BGS_014',
      atk: 3,
      health: 5,
      taunt: true,
      divineShield: true,
      poisonous: true,
      windfury: true,
      reborn: true,
      cost: 2,
    }),
    42,
    true,
  );
  assert.equal(entity.entityId, 42);
  assert.equal(entity.cardId, 'BGS_014');
  assert.equal(entity.attack, 3);
  assert.equal(entity.health, 5);
  assert.equal(entity.maxHealth, 5);
  assert.equal(entity.friendly, true);
  assert.equal(entity.taunt, true);
  assert.equal(entity.divineShield, true);
  assert.equal(entity.poisonous, true);
  assert.equal(entity.venomous, false, '永久剧毒不得伪装成一次性毒性');
  assert.equal(entity.windfury, true);
  assert.equal(entity.reborn, true);
  assert.deepEqual(entity.enchantments, []);
  assert.equal(entity.tavernTier, 2, '无 techLevel 时退回 cost 兜底');
  assert.equal(entity.cleave, false);
  assert.equal(entity.definitelyDead, false);

  const venom = simMinionToBoardEntity(
    m({ cardId: 'BGS_VENOM', atk: 1, health: 1, venomous: true }),
    43,
    true,
  );
  assert.equal(venom.venomous, true);
  assert.equal(venom.poisonous, false);
});

test('bgSimPro: techLevel / cleave / 超级风怒的 BoardEntity 映射', () => {
  const entity = simMinionToBoardEntity(
    m({
      cardId: 'BGS_032',
      atk: 4,
      health: 4,
      cleave: true,
      megaWindfury: true,
      techLevel: 5,
      cost: 3,
    }),
    7,
    false,
  );
  assert.equal(entity.cleave, true, '顺劈不再硬编码 false');
  // B-19：超级风怒盘面在上游早拒（simProAllowed），映射层不再做「折叠为风怒」的死代码
  assert.equal(entity.windfury, false, '映射层不把超级风怒伪装成风怒');
  assert.equal(
    simMinionToBoardEntity(m({ cardId: 'X', atk: 1, health: 1, windfury: true }), 8, true).windfury,
    true,
  );
  assert.equal(entity.tavernTier, 5, '优先真实 techLevel 而非 cost');
});

test('bgSimPro: buildBattleInfo 双方盘面与 options', () => {
  const info = buildBattleInfo(
    [m({ cardId: 'A', atk: 1, health: 1, poisonous: true })],
    [m({ cardId: 'B', atk: 10, health: 10 })],
    {
      myHero: 'TB_BaconShop_HERO_01',
      oppHero: 'TB_BaconShop_HERO_02',
      myTier: 3,
      oppTier: 4,
      myHealth: 17,
      oppHealth: 9,
      currentTurn: 5,
      numberOfPlayersAlive: 8,
      damageCapKnown: true,
      myTeammate: {
        board: [m({ cardId: 'TM', atk: 2, health: 3 })],
        hero: 'TB_BaconShop_HERO_03',
        tier: 2,
        health: 12,
      },
      oppTeammate: {
        board: [m({ cardId: 'OT', atk: 4, health: 5 })],
        hero: 'TB_BaconShop_HERO_04',
        tier: 5,
        health: 6,
      },
    },
    200,
  );
  assert.equal(info.playerBoard.board.length, 1);
  assert.equal(info.opponentBoard.board.length, 1);
  assert.equal(info.playerBoard.player.cardId, 'TB_BaconShop_HERO_01');
  assert.equal(info.opponentBoard.player.cardId, 'TB_BaconShop_HERO_02');
  assert.equal(info.playerBoard.player.tavernTier, 3);
  assert.equal(info.opponentBoard.player.tavernTier, 4);
  assert.equal(info.playerBoard.player.hpLeft, 17);
  assert.equal(info.opponentBoard.player.hpLeft, 9);
  assert.equal(info.playerBoard.player.startOfCombatDone, true);
  assert.equal(info.opponentBoard.player.startOfCombatDone, true);
  assert.equal(info.playerTeammateBoard?.board[0]?.cardId, 'TM');
  assert.equal(info.playerTeammateBoard?.player.friendly, true);
  assert.equal(info.playerTeammateBoard?.player.hpLeft, 12);
  assert.equal(info.opponentTeammateBoard?.board[0]?.cardId, 'OT');
  assert.equal(info.opponentTeammateBoard?.player.friendly, false);
  assert.equal(info.opponentTeammateBoard?.player.tavernTier, 5);
  assert.equal(info.gameState.currentTurn, 5);
  assert.equal(info.gameState.numberOfPlayersAlive, 8);
  assert.equal(info.options.applyDamageCap, true);
  assert.equal(info.playerBoard.board[0].friendly, true);
  assert.equal(info.opponentBoard.board[0].friendly, false);
  assert.equal(info.options.numberOfSimulations, 200);
  assert.equal(info.options.skipInfoLogs, true);
  assert.deepEqual(info.playerBoard.board[0].enchantments, []);
});

test('bgSimPro: Duo 主盘空而队友存活时提升队友为实际主战盘', () => {
  const info = buildBattleInfo([], [], {
    myHero: 'MY_EMPTY',
    myTier: 2,
    myHealth: 11,
    oppHero: 'OPP_EMPTY',
    oppTier: 3,
    oppHealth: 12,
    myTeammate: {
      board: [m({ cardId: 'MY_ACTIVE', atk: 5, health: 6 })],
      hero: 'MY_MATE',
      tier: 5,
      health: 21,
    },
    oppTeammate: {
      board: [m({ cardId: 'OPP_ACTIVE', atk: 7, health: 8 })],
      hero: 'OPP_MATE',
      tier: 6,
      health: 22,
    },
  });
  assert.equal(info.playerBoard.board[0]?.cardId, 'MY_ACTIVE');
  assert.equal(info.playerBoard.player.cardId, 'MY_MATE');
  assert.equal(info.playerBoard.player.tavernTier, 5);
  assert.equal(info.playerBoard.player.hpLeft, 21);
  assert.equal(info.playerTeammateBoard?.board.length, 0);
  assert.equal(info.playerTeammateBoard?.player.cardId, 'MY_EMPTY');
  assert.equal(info.opponentBoard.board[0]?.cardId, 'OPP_ACTIVE');
  assert.equal(info.opponentBoard.player.cardId, 'OPP_MATE');
  assert.equal(info.opponentTeammateBoard?.board.length, 0);
  assert.equal(info.opponentTeammateBoard?.player.cardId, 'OPP_EMPTY');
});

test('bgSimPro: 离线夹具驱动真实 worker/官方引擎', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  assert.equal(await ensureBgSimProCards(), true, '测试生成的本地卡牌缓存必须可读');

  const iterations = 64;
  const r = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10, techLevel: 2 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1, techLevel: 1 })],
    {
      myHero: FIXTURE_HERO_A,
      oppHero: FIXTURE_HERO_B,
      myTier: 2,
      oppTier: 1,
      myHealth: 1,
      oppHealth: 1,
      currentTurn: 9,
      numberOfPlayersAlive: 4,
    },
    iterations,
  );
  assert.ok(r, '离线夹具下官方引擎必须返回结果，不得 skip/回退 null');
  assert.equal(r.engine, 'pro', '官方引擎结果须带 pro 标记（区分 basic 估算）');
  assert.equal(r.win + r.tie + r.loss, iterations);
  assert.equal(r.win, iterations, '10/10 对 1/1 的无技能 1v1 必须稳定获胜');
  assert.equal(r.tie, 0);
  assert.equal(r.loss, 0);
  assert.equal(r.lethalWin, iterations, '对手仅 1 点有效生命时，所有获胜分支均应致死');
  assert.equal(r.lethalLoss, 0);
  assert.ok((r.maxDmgDealt ?? 0) >= (r.minDmgDealt ?? 0));
});

test('bgSimPro: Duo 四盘由官方引擎执行接力', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  const iterations = 32;
  const r = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10, techLevel: 2 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1, techLevel: 1 })],
    {
      myHero: FIXTURE_HERO_A,
      oppHero: FIXTURE_HERO_B,
      myTier: 2,
      oppTier: 1,
      myHealth: 20,
      oppHealth: 20,
      myTeammate: {
        board: [m({ cardId: FIXTURE_BIG, atk: 10, health: 10, techLevel: 2 })],
        hero: FIXTURE_HERO_A,
        tier: 2,
        health: 20,
      },
      oppTeammate: {
        board: [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1, techLevel: 1 })],
        hero: FIXTURE_HERO_B,
        tier: 1,
        health: 20,
      },
    },
    iterations,
  );
  assert.ok(r, 'Duo 四盘输入必须由官方引擎返回结果');
  assert.equal(r.win + r.tie + r.loss, iterations);
  assert.equal(r.win, iterations);
});

test('bgSimPro: shutdown 结掉进行中的 promise，不挂起', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  const p = simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    10,
  );
  await shutdownBgSimPro();
  assert.equal(await p, null);
});

test('bgSimPro: 任务超时路径不挂起', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  setBgSimProJobTimeoutMs(1);
  const r = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    2000,
  );
  // 1ms 超时下 worker 首次启动（加载模块+卡牌缓存）必然来不及：结果必须为 null
  assert.equal(r, null, '超时任务必须立即结为 null，不得挂起或返回过期结果');
});

test('bgSimPro: 超时终止旧线程后新任务仍被调度（generation 不串扰）', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  setBgSimProJobTimeoutMs(1);
  const first = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    2000,
  );
  assert.equal(first, null, '超时任务应立即结为 null（上层回退 basic）');
  // 旧线程 terminate 期间提交新任务：应排队等新代次 worker，
  // 不得挂起，也不得吃到旧线程的迟到结果。
  setBgSimProJobTimeoutMs(15_000);
  const iterations = 16;
  const second = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    iterations,
  );
  assert.ok(second, '旧 worker 超时后，新代次必须用离线缓存成功完成，不得宽松接受 null');
  assert.equal(second.engine, 'pro');
  assert.equal(second.win + second.tie + second.loss, iterations);
  assert.equal(second.win, iterations);
});

test('bgSimPro: 启用 pro 时 basic 缺省迭代联动降为占位档', () => {
  const mine = [m({ cardId: 'A', atk: 1, health: 1 })];
  const opp = [m({ cardId: 'B', atk: 1, health: 1 })];
  try {
    setBgSimProEnabled(true);
    const placeholder = simulateBattle(mine, opp, 1, 1);
    assert.equal(placeholder.iterations, 500, 'pro 可用时 basic 只作即时占位');
    assert.equal(placeholder.engine, 'basic', '占位结果仍是 basic 估算标记');
  } finally {
    setBgSimProEnabled(false);
  }
  assert.equal(simulateBattle(mine, opp, 1, 1).iterations, 2000, '关闭 pro 后恢复缺省迭代');
});

test('超时双轨语义：交互 race（2.5s）与 worker 兜底（90s）是两条独立超时线', () => {
  // 旧测试名断言「与 worker 一致为 2.5s」——该"事实"从来不成立（P1-4）：
  // BG_SIM_PRO_TIMEOUT_MS 是交互路径（IPC 重摆）的等待上限，
  // DEFAULT_JOB_TIMEOUT_MS 是 worker 侧单作业硬上限（防线程挂死），语义不同、数值有意不同。
  assert.equal(BG_SIM_PRO_TIMEOUT_MS, 2500, '交互等待上限');
  assert.equal(DEFAULT_JOB_TIMEOUT_MS, 90_000, 'worker 作业硬上限');
  assert.ok(
    BG_SIM_PRO_TIMEOUT_MS < DEFAULT_JOB_TIMEOUT_MS,
    '交互线必须远短于兜底线：交互超时依赖 raced API 主动作废作业，而非等 worker 硬超时',
  );
});

test('bgSimPro: buildBattleInfo 把 ctx.anomalies 填入 gameState.anomalies（去空去重截断）', () => {
  const mine = [m({ cardId: 'A', atk: 1, health: 1 })];
  const opp = [m({ cardId: 'B', atk: 1, health: 1 })];
  const info = buildBattleInfo(mine, opp, {
    anomalies: ['BG27_Anomaly_802', '', 'BG27_Anomaly_802', 'BG31_Anomaly_112'],
  });
  assert.deepEqual(
    info.gameState.anomalies,
    ['BG27_Anomaly_802', 'BG31_Anomaly_112'],
    '异常必须进入引擎 gameState（P0-2），空串/重复须净化',
  );
  assert.deepEqual(buildBattleInfo(mine, opp, {}).gameState.anomalies, [], '无异常时保持空数组');
});

test('bgSimPro: buildBattleInfo 只在非空时写入 validTribes', () => {
  const mine = [m({ cardId: 'A', atk: 1, health: 1 })];
  const opp = [m({ cardId: 'B', atk: 1, health: 1 })];
  const withTribes = buildBattleInfo(mine, opp, { validTribes: [14, 20] });
  assert.deepEqual(withTribes.gameState.validTribes, [14, 20]);
  assert.equal(
    'validTribes' in buildBattleInfo(mine, opp, {}).gameState,
    false,
    '未知部落保持缺省，不写空数组',
  );
  assert.equal('validTribes' in buildBattleInfo(mine, opp, { validTribes: [] }).gameState, false);
});

test('bgSimPro: simMinionToBoardEntity 把 enchantCardIds 映射为 enchantments', () => {
  const entity = simMinionToBoardEntity(
    m({ cardId: 'A', atk: 1, health: 1, enchantCardIds: ['BG21_000e', 'BG31_176e'] }),
    9,
    true,
  );
  assert.deepEqual(entity.enchantments, [
    { cardId: 'BG21_000e', timing: 1 },
    { cardId: 'BG31_176e', timing: 2 },
  ]);
  const info = buildBattleInfo(
    [m({ cardId: 'A', atk: 1, health: 1, enchantCardIds: ['BG21_000e'] })],
    [m({ cardId: 'B', atk: 1, health: 1 })],
  );
  assert.deepEqual(info.playerBoard.board[0].enchantments, [{ cardId: 'BG21_000e', timing: 1 }]);
});

test('bgSimPro: 异常白名单判定——名单内放行，名单外交由 tracker fail-close', () => {
  assert.ok(BG_SIM_PRO_SUPPORTED_ANOMALIES.size >= 9, '白名单是核实过的引擎分支集合');
  for (const id of BG_SIM_PRO_SUPPORTED_ANOMALIES) {
    assert.equal(isBgSimProSupportedAnomaly(id), true, `${id} 应在白名单内`);
  }
  assert.equal(isBgSimProSupportedAnomaly('BG27_Anomaly_000'), false, '未核实的异常不得放行');
  assert.equal(isBgSimProSupportedAnomaly(''), false);
});

test('bgSimPro: simulateBattleProRaced 未超时正常返回 pro 结果', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  const iterations = 16;
  const r = await simulateBattleProRaced(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10, techLevel: 2 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1, techLevel: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B, myTier: 2, oppTier: 1 },
    iterations,
    30_000,
  );
  assert.ok(r, '预算充足时 raced 必须拿到官方引擎结果');
  assert.equal(r.engine, 'pro');
  assert.equal(r.win + r.tie + r.loss, iterations);
  assert.equal(r.win, iterations);
});

test('bgSimPro: 自动流与交互流互不作废（B-04），同流新任务才顶掉旧任务', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  const mine = [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })];
  const opp = [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })];
  const ctx = { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B };
  // 先提交自动模拟，紧接着提交交互重摆：以前后者会把前者静默作废成 null
  const auto = simulateBattlePro(mine, opp, ctx, 8);
  const interactive = simulateBattleProRaced(mine, opp, ctx, 8, 30_000);
  const [a, b] = await Promise.all([auto, interactive]);
  assert.ok(a, '交互重摆不得作废正在跑的自动模拟');
  assert.ok(b, '交互重摆自身也必须拿到结果');
  assert.equal(a.engine, 'pro');
  assert.equal(b.engine, 'pro');
  // 同一条流：后提交的自动任务作废先提交的（既有语义保留）
  const stale = simulateBattlePro(mine, opp, ctx, 8);
  const fresh = simulateBattlePro(mine, opp, ctx, 8);
  const [s1, s2] = await Promise.all([stale, fresh]);
  assert.equal(s1, null, '同流旧任务被新任务作废');
  assert.ok(s2);
  assert.equal(debugBgSimProState().inflight, 0, '结算后无残留 inflight');
  assert.equal(debugBgSimProState().queued, 0);
});

test('bgSimPro: simulateBattleProRaced 交互超时 → null，只放弃等待、不终止热 worker（B-05）', async (t) => {
  configureOfflineCards(t);
  setBgSimProEnabled(true);
  // 预热一次成功模拟：让 worker 就绪，排除冷启动路径（那走的是排队/初始化逻辑）
  const warm = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    8,
  );
  assert.ok(warm, '预热模拟必须成功');
  const before = debugBgSimProState();
  // 1ms 交互超时下 worker 消息往返必然来不及：raced 立即结 null
  const raced = await simulateBattleProRaced(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B },
    2000,
    1,
  );
  assert.equal(raced, null, '交互超时必须立即返回 null（调用方回退 basic）');
  const after = debugBgSimProState();
  assert.equal(
    after.generation,
    before.generation,
    '交互超时不得升代次 / terminate：热 worker 与已加载卡库必须保留（B-05）',
  );
  assert.equal(after.hasWorker, true, 'worker 仍在');
  assert.equal(after.inflight, 0, '被放弃的作业不再挂在 inflight 上');
  // 放弃等待后调度未被卡死：被放弃的作业算完即放行队列，新任务在同一 worker 上成功
  const iterations = 16;
  const next = await simulateBattlePro(
    [m({ cardId: FIXTURE_BIG, atk: 10, health: 10, techLevel: 2 })],
    [m({ cardId: FIXTURE_SMALL, atk: 1, health: 1, techLevel: 1 })],
    { myHero: FIXTURE_HERO_A, oppHero: FIXTURE_HERO_B, myTier: 2, oppTier: 1 },
    iterations,
  );
  assert.ok(next, '放弃旧作业后新任务必须能在同一热 worker 上完成');
  assert.equal(next.engine, 'pro');
  assert.equal(next.win + next.tie + next.loss, iterations);
  assert.equal(debugBgSimProState().generation, before.generation, '全程未重建 worker');
});

test('B6：预热即起 worker 并回传引擎卡表，不需要先跑一场战斗', async (t) => {
  configureOfflineCards(t);
  setBgEngineCardIds(null);
  t.after(() => setBgEngineCardIds(null));
  setBgSimProEnabled(true);
  assert.equal(bgEngineCardsKnown(), false, '前置：卡表未知');
  prewarmBgSimPro();
  assert.equal(debugBgSimProState().hasWorker, true, '预热立即起线程');
  const deadline = Date.now() + 10_000;
  while (!bgEngineCardsKnown() && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.equal(bgEngineCardsKnown(), true, '预热必须把引擎卡表键集带回主进程（B2 依赖它）');
  assert.equal(
    bgEngineKnowsCard('BG30_MagicItem_303'),
    true,
    '键集来自引擎 cardMappings（该饰品引擎确有实现）',
  );
  assert.equal(bgEngineKnowsCard('HM_NOT_A_REAL_CARD'), false);
  assert.equal(debugBgSimProState().inflight, 0, '预热不占作业槽');
});

test('B6：作业带取消检查点（intermediateResults 非 0），否则作废任务也要跑满', () => {
  const info = buildBattleInfo([m({ cardId: 'A', atk: 1, health: 1 })], [], {}, 2000);
  assert.equal(info.options.intermediateResults, BG_SIM_CANCEL_CHECK_ITERS);
  assert.ok(
    (info.options.intermediateResults ?? 0) > 0,
    '引擎只在中间结果处 yield；为 0 就没有任何取消机会',
  );
  assert.ok(2000 / (info.options.intermediateResults ?? 1) >= 4, '检查点太稀疏等于不能取消');
});
