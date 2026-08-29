import test from 'node:test';
import assert from 'node:assert/strict';
import { simulateBattle } from '../bgSim';
import {
  MAX_SIM_BOARD_SIZE,
  MAX_SIM_STAT,
  parseSimBattlePayload,
  sanitizeSimBoard,
  sanitizeSimHealth,
  sanitizeSimHeroId,
  sanitizeSimIterations,
  sanitizeSimPositiveInt,
  simBoardHasMegaWindfury,
  simDamageCapKnown,
  simKnownHealth,
  simProAllowed,
  simProResultReady,
  boardToSimPayload,
} from '../bgSimSanitize';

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
