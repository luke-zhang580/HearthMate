/**
 * 抽牌概率纯函数（src/shared/overlay/prob.ts）的单测。
 *
 * 这是记牌器里唯一一处「算出来的数字直接上屏」的地方，错了没人看得出来，
 * 所以逐档对着手算值锁死，并且专门盯住两类会静默出错的输入：
 * 分母为 0 / 份数超过牌库（NaN 与 >1 的概率），以及「抽光了」必须留空而不是 0.0%。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DRAW_WITHIN_STEPS,
  drawOddsFor,
  drawWithinChance,
  formatDrawPct,
  nextDrawChance,
} from '../../shared/overlay/prob';

/** 小数比较到 1e-9：这些值都是几步有理数运算，不该有更大误差 */
const near = (a: number, b: number, msg?: string): void => {
  assert.ok(Math.abs(a - b) < 1e-9, msg ?? `期望 ${b}，实际 ${a}`);
};

test('nextDrawChance：k/N；牌库空或已抽光都是 0，不是 NaN', () => {
  near(nextDrawChance(2, 30), 2 / 30);
  near(nextDrawChance(1, 3), 1 / 3);
  near(nextDrawChance(3, 3), 1, '整副都是这张牌 → 必中');
  assert.equal(nextDrawChance(0, 30), 0);
  // 分母 0：0/0 会是 NaN，上屏就是「NaN%」
  assert.equal(nextDrawChance(2, 0), 0);
  assert.equal(nextDrawChance(-1, 30), 0);
  // 份数比牌库还多（模型出偏差时）夹到 1，不许给出 >100% 的概率
  assert.equal(nextDrawChance(5, 3), 1);
  assert.equal(nextDrawChance(Number.NaN, 30), 0);
});

test('drawWithinChance：超几何 1 − C(N−k,d)/C(N,d)，逐档对手算值', () => {
  // 30 张牌 2 份：1 − (28/30) = 1/15；1 − (28·27)/(30·29) = 1 − 252/290
  near(drawWithinChance(2, 30, 1), 2 / 30);
  near(drawWithinChance(2, 30, 2), 1 - (28 / 30) * (27 / 29));
  near(drawWithinChance(2, 30, 3), 1 - (28 / 30) * (27 / 29) * (26 / 28));
  // 抽到把非 X 的牌抽完为止 → 必中
  near(drawWithinChance(1, 3, 3), 1);
  near(drawWithinChance(2, 3, 2), 1);
  // 边界：0 抽、0 份、空牌库
  assert.equal(drawWithinChance(2, 30, 0), 0);
  assert.equal(drawWithinChance(0, 30, 3), 0);
  assert.equal(drawWithinChance(2, 0, 3), 0);
  // 单调不减：多抽一次概率不会变小
  let prev = 0;
  for (let d = 1; d <= 10; d++) {
    const now = drawWithinChance(2, 30, d);
    assert.ok(now >= prev, `第 ${d} 抽的累计概率反而变小了`);
    prev = now;
  }
});

test('formatDrawPct：一位小数百分比，夹在 0–100 之间', () => {
  assert.equal(formatDrawPct(2 / 3), '66.7%');
  assert.equal(formatDrawPct(1 / 3), '33.3%');
  assert.equal(formatDrawPct(0), '0.0%');
  assert.equal(formatDrawPct(1), '100.0%');
  assert.equal(formatDrawPct(1.5), '100.0%');
  assert.equal(formatDrawPct(-0.2), '0.0%');
  assert.equal(formatDrawPct(Number.NaN), '', 'NaN 不许上屏，留空让调用方决定');
});

test('drawOddsFor：抽光的牌返回 null（那一格必须留空，不能写 0.0%）', () => {
  assert.equal(drawOddsFor(0, 30), null);
  assert.equal(drawOddsFor(2, 0), null);
  const odds = drawOddsFor(2, 30);
  assert.ok(odds);
  near(odds!.next, 2 / 30);
  assert.deepEqual(
    odds!.within.map((w) => w.draws),
    [...DRAW_WITHIN_STEPS],
  );
  near(odds!.within[0]!.chance, drawWithinChance(2, 30, 2));
  near(odds!.within[1]!.chance, drawWithinChance(2, 30, 3));
  // 档位可指定（将来若加「本回合内」之类的档）
  assert.deepEqual(
    drawOddsFor(1, 10, [5])!.within.map((w) => w.draws),
    [5],
  );
});
