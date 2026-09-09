import test from 'node:test';
import assert from 'node:assert/strict';
import {
  atLeastOneDrawProb,
  atLeastOneHoldPercent,
  holdChanceForCard,
  drawCumPercents,
} from '../hs/holdChance';

test('atLeastOneHoldPercent: 3 张未结算、1 张未知手牌、每张单卡 33%', () => {
  assert.equal(atLeastOneHoldPercent(1, 3, 1), 33);
});

test('atLeastOneHoldPercent: 无法抽满非目标则 100%；无未知手牌或无剩余则 0', () => {
  assert.equal(atLeastOneHoldPercent(2, 2, 1), 100);
  assert.equal(atLeastOneHoldPercent(1, 3, 0), 0);
  assert.equal(atLeastOneHoldPercent(0, 3, 1), 0);
  // 未知手牌比池还多是记账不一致：按池已抽完计 → 100%，不能断言「绝对不在手」（C-18）
  assert.equal(atLeastOneHoldPercent(1, 2, 3), 100);
  assert.equal(Math.round(atLeastOneDrawProb(1, 3, 1) * 100), 33);
  assert.equal(atLeastOneDrawProb(2, 2, 1), 1);
  assert.equal(atLeastOneDrawProb(1, 2, 5), 1);
  assert.equal(atLeastOneDrawProb(0, 3, 1), 0);
  assert.deepEqual(drawCumPercents(1, 3), { p2: 67, p3: 100 });
  assert.equal(drawCumPercents(0, 3), undefined);
});

test('atLeastOneHoldPercent: 30 张牌库 2 副本 4 张未知手牌约为 25%', () => {
  assert.equal(atLeastOneHoldPercent(2, 30, 4), 25);
});

test('holdChanceForCard: 已知在手为 100；无未知槽不猜', () => {
  assert.equal(
    holdChanceForCard({ remaining: 0, pool: 2, unknownHand: 0, knownInHand: true }),
    100,
  );
  assert.equal(
    holdChanceForCard({ remaining: 1, pool: 3, unknownHand: 0, knownInHand: false }),
    undefined,
  );
  assert.equal(
    holdChanceForCard({ remaining: 1, pool: 3, unknownHand: 1, knownInHand: false }),
    33,
  );
});

test('atLeastOneDrawProb: NaN / Infinity 不进乘法链，一律 0（C-18）', () => {
  assert.equal(atLeastOneDrawProb(Number.NaN, 3, 1), 0);
  assert.equal(atLeastOneDrawProb(1, Number.NaN, 1), 0);
  assert.equal(atLeastOneDrawProb(1, 3, Number.NaN), 0);
  assert.equal(atLeastOneDrawProb(1, Number.POSITIVE_INFINITY, 1), 0);
  assert.equal(Number.isNaN(atLeastOneDrawProb(2, 30, 4)), false);
});
