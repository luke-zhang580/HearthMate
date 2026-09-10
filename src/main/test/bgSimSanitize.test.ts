import test from 'node:test';
import assert from 'node:assert/strict';
import { simulateBattle } from '../bgSim';
import {
  MAX_SIM_BOARD_SIZE,
  MAX_SIM_STAT,
  MAX_SIM_ENCHANTS,
  parseSimBattlePayload,
  sanitizeSimBoard,
  sanitizeSimEnchantCardIds,
  sanitizeSimHealth,
  sanitizeSimHeroId,
  sanitizeSimIterations,
  sanitizeSimPositiveInt,
  sanitizeSimValidTribes,
  sanitizeSimAvailableRaces,
  sanitizeSimAnomalies,
  simBoardHasMegaWindfury,
  simDamageCapKnown,
  simKnownHealth,
  simProAllowed,
  simProResultReady,
  boardToSimPayload,
} from '../bgSimSanitize';
import * as sanitizeMod from '../bgSimSanitize';
import { MAX_SIM_ITERATIONS as ENGINE_MAX_SIM_ITERATIONS } from '../bgSim';

const SEED = 1;

test('sanitizeSimBoard: 全部关键词经净化后保留（含 venomous）', () => {
  const [m] = sanitizeSimBoard([
    {
      cardId: 'BGS_VENOM',
      atk: 1,
      health: 1,
      taunt: true,
      divineShield: true,
      poisonous: true,
      venomous: true,
      windfury: true,
      reborn: true,
      cleave: true,
      megaWindfury: true,
      cost: 3,
      techLevel: 4,
    },
  ]);
  assert.equal(m.taunt, true);
  assert.equal(m.divineShield, true);
  assert.equal(m.poisonous, true);
  assert.equal(m.venomous, true);
  assert.equal(m.windfury, true);
  assert.equal(m.reborn, true);
  assert.equal(m.cleave, true);
  assert.equal(m.megaWindfury, true);
  assert.equal(m.cost, 3);
  assert.equal(m.techLevel, 4);
  const mapped = boardToSimPayload([
    { cardId: 'X', atk: undefined, health: 2, cleave: true, megaWindfury: true },
  ]);
  assert.equal(mapped[0].atk, 0);
  assert.equal(mapped[0].health, 2);
  assert.equal(mapped[0].cleave, true);
  assert.equal(mapped[0].megaWindfury, true);
});

test('sanitizeSimBoard: 丢掉 venomous 会把毒性 1/1 vs 大体格打成全负', () => {
  const mine = [
    { cardId: 'V', atk: 1, health: 1, venomous: true },
    { cardId: 'F', atk: 0, health: 1 },
  ];
  const opp = [{ cardId: 'TANK', atk: 10, health: 50 }];
  const kept = simulateBattle(sanitizeSimBoard(mine), sanitizeSimBoard(opp), 1, 1, 200, SEED);
  const dropped = simulateBattle(
    sanitizeSimBoard(mine).map((m) => {
      const { venomous: _v, ...rest } = m;
      return rest;
    }),
    sanitizeSimBoard(opp),
    1,
    1,
    200,
    SEED,
  );
  assert.equal(kept.win, 200, '多随从先手 + 毒性秒杀大体格，我方剩 0 攻占位');
  assert.equal(dropped.loss, 200, '丢失毒性后 1/1 被反击打死，占位随后被清');
});

test('sanitizeSimBoard: 截断 7 只、拒绝非法输入', () => {
  assert.deepEqual(sanitizeSimBoard(null), []);
  const eight = Array.from({ length: 8 }, (_, i) => ({ cardId: `M${i}`, atk: 1, health: 1 }));
  assert.equal(sanitizeSimBoard(eight).length, MAX_SIM_BOARD_SIZE);
  assert.equal(sanitizeSimIterations(99999), 5000);
  assert.equal(sanitizeSimIterations('nope'), undefined);
});

test('sanitizeSimHealth / positiveInt / heroId：非法与空串丢弃', () => {
  assert.equal(sanitizeSimHealth(30), 30);
  assert.equal(sanitizeSimHealth(0), undefined);
  assert.equal(sanitizeSimHealth(-1), undefined);
  assert.equal(sanitizeSimHealth('nope'), undefined);
  assert.equal(sanitizeSimHealth(1e9), MAX_SIM_STAT);
  assert.equal(sanitizeSimPositiveInt(3.9, 8), 3);
  assert.equal(sanitizeSimPositiveInt(99, 8), 8);
  assert.equal(sanitizeSimPositiveInt(0, 8), undefined);
  assert.equal(sanitizeSimHeroId('TB_BaconShop_HERO_01'), 'TB_BaconShop_HERO_01');
  assert.equal(sanitizeSimHeroId(''), undefined);
  assert.equal(sanitizeSimHeroId(12), undefined);
  assert.equal(sanitizeSimHeroId('x'.repeat(80))?.length, 64);
});

test('parseSimBattlePayload：非对象当空盘；字段钳制', () => {
  assert.deepEqual(parseSimBattlePayload(null).mine, []);
  assert.equal(parseSimBattlePayload({ myTier: 99 }).myTier, 7);
  assert.equal(parseSimBattlePayload({ myHealth: 0 }).myHealth, undefined);
  const parsed = parseSimBattlePayload({
    mine: [{ cardId: 'A', atk: 1, health: 1, megaWindfury: true }],
    opp: [{ cardId: 'B', atk: 1, health: 1 }],
    myHero: 'TB_BaconShop_HERO_01',
    currentTurn: 3.8,
    numberOfPlayersAlive: 9,
  });
  assert.equal(parsed.mine[0].megaWindfury, true);
  assert.equal(parsed.myHero, 'TB_BaconShop_HERO_01');
  assert.equal(parsed.currentTurn, 3);
  assert.equal(parsed.numberOfPlayersAlive, 8);
  assert.equal(parsed.searchBest, false);
  assert.equal(parseSimBattlePayload({ searchBest: true }).searchBest, true);
  assert.equal(simBoardHasMegaWindfury(parsed.mine, parsed.opp), true);
  assert.equal(simProAllowed(parsed.mine, parsed.opp), false);
  assert.equal(simProAllowed([], []), true);
  assert.equal(simProResultReady({ winner: 'me' }), true);
  assert.equal(simProResultReady(null), false);
  assert.equal(simDamageCapKnown(15), true);
  assert.equal(simDamageCapKnown(undefined), false);
  assert.equal(simDamageCapKnown(null), true);
  assert.deepEqual(simKnownHealth({ damageCapKnown: true, myHealth: 30, oppHealth: undefined }), {
    mine: true,
    opp: false,
  });
  assert.deepEqual(simKnownHealth({ damageCapKnown: false, myHealth: 30, oppHealth: 40 }), {
    mine: false,
    opp: false,
  });
});

test('sanitizeSimValidTribes / availableRaces：合法通过、超限截断、类型错误拒绝', () => {
  assert.deepEqual(sanitizeSimValidTribes([14, 20, 14]), [14, 20]);
  assert.deepEqual(sanitizeSimValidTribes(['17', 23]), [17, 23]);
  assert.equal(
    sanitizeSimValidTribes([6, 1, -14, 1.5, 'nope']),
    undefined,
    '非酒馆 Race 丢弃后为空',
  );
  assert.equal(sanitizeSimValidTribes(null), undefined);
  assert.equal(sanitizeSimValidTribes({}), undefined);
  const tooMany = [11, 14, 15, 17, 18, 20, 23, 24, 43, 92, 99];
  assert.equal(sanitizeSimValidTribes(tooMany)?.length, 10);
  assert.deepEqual(sanitizeSimAvailableRaces(['MURLOC', 'BEAST', 'HUMAN']), [14, 20]);
  assert.equal(sanitizeSimAvailableRaces([]), undefined);
  assert.equal(sanitizeSimAvailableRaces(['HUMAN']), undefined);
  const fromRaces = parseSimBattlePayload({ availableRaces: ['NAGA', 'PIRATE'] });
  assert.deepEqual(fromRaces.validTribes, [23, 92]);
  const fromInts = parseSimBattlePayload({ validTribes: [14], availableRaces: ['DRAGON'] });
  assert.deepEqual(fromInts.validTribes, [14], 'validTribes 优先于 availableRaces');
  assert.equal(parseSimBattlePayload({}).validTribes, undefined);
});

test('sanitizeSimEnchantCardIds / sanitizeSimBoard：附魔白名单', () => {
  assert.deepEqual(sanitizeSimEnchantCardIds(['BG21_000e', 'BG31_176e']), [
    'BG21_000e',
    'BG31_176e',
  ]);
  assert.equal(sanitizeSimEnchantCardIds([1, null, {}]), undefined);
  assert.equal(sanitizeSimEnchantCardIds('BG21_000e'), undefined);
  const nine = Array.from({ length: 9 }, (_, i) => `E${i}`);
  assert.equal(sanitizeSimEnchantCardIds(nine)?.length, MAX_SIM_ENCHANTS);
  assert.equal(sanitizeSimEnchantCardIds(['x'.repeat(80)])?.[0]?.length, 64);
  const [m] = sanitizeSimBoard([
    { cardId: 'M', atk: 1, health: 1, enchantCardIds: ['BG21_000e', '', 12, 'BG31_176e'] },
  ]);
  assert.deepEqual(m.enchantCardIds, ['BG21_000e', 'BG31_176e']);
  const mapped = boardToSimPayload([
    { cardId: 'X', atk: 1, health: 1, enchantCardIds: ['BG21_000e'] },
  ]);
  assert.deepEqual(mapped[0].enchantCardIds, ['BG21_000e']);
});

test('sanitizeSimAnomalies：白名单放行、名单外丢弃', () => {
  assert.deepEqual(sanitizeSimAnomalies(['BG27_Anomaly_802', 'BG27_Anomaly_000']), [
    'BG27_Anomaly_802',
  ]);
  assert.deepEqual(sanitizeSimAnomalies(['', 12, null]), []);
  assert.deepEqual(parseSimBattlePayload({ anomalies: ['BG27_Anomaly_802'] }).anomalies, [
    'BG27_Anomaly_802',
  ]);
});

test('B-13：splitSimAnomalies 区分名单内 / 名单外；simManualBlockReason 纯判定', () => {
  const { splitSimAnomalies, simManualBlockReason, simBlockError } = sanitizeMod;
  const split = splitSimAnomalies([
    'BG27_Anomaly_802',
    'BG27_Anomaly_000',
    '',
    7,
    'BG27_Anomaly_802',
  ]);
  assert.deepEqual(split, { accepted: ['BG27_Anomaly_802'], rejected: ['BG27_Anomaly_000'] });
  assert.equal(
    simManualBlockReason({
      rejectedAnomalies: ['X'],
      anomalies: [],
      megaWindfury: false,
      live: 'duo',
    }),
    'anomaly',
    '入参携带名单外异常优先于对局原因',
  );
  assert.equal(
    simManualBlockReason({
      rejectedAnomalies: [],
      anomalies: [],
      megaWindfury: true,
      live: 'trinket',
    }),
    'trinket',
  );
  assert.equal(
    simManualBlockReason({
      rejectedAnomalies: [],
      anomalies: ['BG27_Anomaly_802'],
      megaWindfury: true,
    }),
    'mega-windfury',
  );
  assert.equal(
    simManualBlockReason({
      rejectedAnomalies: [],
      anomalies: ['BG27_Anomaly_802'],
      megaWindfury: false,
    }),
    undefined,
  );
  assert.equal(simBlockError('dark-gift'), 'unsupported:dark-gift');
  const parsed = parseSimBattlePayload({ anomalies: ['BG27_Anomaly_000'] });
  assert.deepEqual(
    parsed.rejectedAnomalies,
    ['BG27_Anomaly_000'],
    'payload 记录被拒异常而非静默丢弃',
  );
  // ipcSchema 的 validator 先 parse 一遍、handler 再 parse 一遍：被拒异常不得被洗掉
  const twice = parseSimBattlePayload(parseSimBattlePayload({ anomalies: ['BG27_Anomaly_000'] }));
  assert.deepEqual(twice.rejectedAnomalies, ['BG27_Anomaly_000'], '二次 parse 幂等');
  assert.deepEqual(
    parseSimBattlePayload(
      parseSimBattlePayload({ anomalies: ['BG27_Anomaly_802', 'BG27_Anomaly_000'] }),
    ).anomalies,
    ['BG27_Anomaly_802'],
  );
});

test('B-02：sanitizeSimExtras 字段重建——手牌上限 10、剥 megaWindfury、任务 ≤ 4、血宝石取整', () => {
  const { sanitizeSimExtras } = sanitizeMod;
  assert.equal(sanitizeSimExtras(null), undefined);
  assert.equal(sanitizeSimExtras({}), undefined, '无有效项 → undefined');
  assert.equal(sanitizeSimExtras({ heroPower: { cardId: '' } }), undefined);
  const e = sanitizeSimExtras({
    heroPower: { cardId: 'HP'.padEnd(80, 'x'), used: 'yes' },
    questRewards: ['Q1', 'Q1', 'Q2', 3, 'Q3', 'Q4', 'Q5'],
    hand: Array.from({ length: 12 }, (_, i) => ({
      cardId: `H${i}`,
      atk: i,
      health: 1,
      megaWindfury: true,
    })),
    bloodGem: { atk: '2.7', health: -3 },
  })!;
  assert.equal(e.heroPower?.cardId.length, 64);
  assert.equal(e.heroPower?.used, false, 'used 只认 true');
  assert.deepEqual(e.questRewards, ['Q1', 'Q2', 'Q3', 'Q4']);
  assert.equal(e.hand?.length, 10);
  assert.ok(
    e.hand!.every((m) => m.megaWindfury === undefined),
    '手牌不得夹带超级风怒进 pro',
  );
  assert.deepEqual(e.bloodGem, { atk: 2, health: 0 });
  const p = parseSimBattlePayload({
    myExtras: { bloodGem: { atk: 1, health: 1 } },
    oppExtras: 'x',
  });
  assert.deepEqual(p.myExtras, { bloodGem: { atk: 1, health: 1 } });
  assert.equal(p.oppExtras, undefined);
});

test('B-19 / B-20：simProAllowed 覆盖任意多盘（含队友）；MAX_SIM_ITERATIONS 与引擎同一常量', () => {
  const { simProAllowed, simBoardHasMegaWindfury, MAX_SIM_ITERATIONS } = sanitizeMod;
  const plain = [{ cardId: 'A', atk: 1, health: 1 }];
  const mega = [{ cardId: 'B', atk: 1, health: 1, megaWindfury: true }];
  assert.equal(simProAllowed(plain, plain), true);
  assert.equal(simProAllowed(plain, plain, plain, mega), false, '队友盘带超级风怒同样不可');
  assert.equal(simBoardHasMegaWindfury(plain, mega), true);
  assert.equal(MAX_SIM_ITERATIONS, ENGINE_MAX_SIM_ITERATIONS, '单源');
});
