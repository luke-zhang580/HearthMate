import test from 'node:test';
import assert from 'node:assert/strict';
import {
  arenaHighWinRuns,
  arenaPatchDateMs,
  arenaRunScoreAvg,
  arenaSeasonRecap,
  arenaSeasonStartTs,
} from '../arenaSeason';
import { snapshotBgHp } from '../bgHpCurve';

test('arenaRunScoreAvg：优先 projectedDeckScore', () => {
  assert.equal(arenaRunScoreAvg([]), undefined);
  assert.equal(
    arenaRunScoreAvg([{ projectedDeckScore: 55, rankScore: 10 }, { rankScore: 45 }]),
    50,
  );
});

test('arenaSeasonRecap / highWins', () => {
  const now = 1_000_000;
  const start = arenaSeasonStartTs(now, now - 1000);
  const recap = arenaSeasonRecap(
    [
      { startTs: now - 10, wins: 12, losses: 1, done: true, score: 56 },
      { startTs: now - 20, wins: 3, losses: 3, done: true, score: 50 },
      { startTs: 1, wins: 12, losses: 0, done: true, score: 99 },
    ],
    start,
  );
  assert.equal(recap.games, 2);
  assert.equal(recap.highWins, 1);
  assert.equal(recap.avgWins, 7.5);
  assert.equal(recap.startTs, start);
  assert.equal(arenaHighWinRuns([{ wins: 10 }, { wins: 9 }]).length, 1);
  const patchNow = Date.parse('2026-08-02T00:00:00Z');
  assert.equal(
    arenaPatchDateMs('2026-08-01T00:00:00Z', patchNow),
    Date.parse('2026-08-01T00:00:00Z'),
  );
  assert.equal(arenaPatchDateMs('not-a-date', patchNow), undefined);
  assert.equal(arenaPatchDateMs('2099-01-01T00:00:00Z', patchNow), undefined);
});

test('snapshotBgHp：同回合去重（返回同一引用）并封顶（B-26 / A-24）', () => {
  const a = snapshotBgHp([], { turn: 1, mine: 30 }, 2);
  const b = snapshotBgHp(a, { turn: 1, mine: 30 }, 2);
  assert.equal(b.length, 1);
  assert.equal(b, a, '无变化必须返回同一引用');
  const c = snapshotBgHp(b, { turn: 2, mine: 25, opp: 20 }, 2);
  const d = snapshotBgHp(c, { turn: 3, mine: 10 }, 2);
  assert.equal(d.length, 2);
  assert.equal(d[0]?.turn, 2);
});

test('arenaSeasonRecap：单次遍历与二次 filter 口径一致（avgWins 只算已结束轮）', () => {
  const start = 100;
  const recap = arenaSeasonRecap(
    [
      { startTs: 100, wins: 12, losses: 2, done: true, score: 60 },
      { startTs: 150, wins: 4, losses: 1 },
      { startTs: 160, wins: 10, losses: 3, done: true },
      { startTs: 99, wins: 12, losses: 0, done: true, score: 99 },
    ],
    start,
  );
  assert.deepEqual(recap, {
    games: 3,
    wins: 26,
    losses: 6,
    highWins: 2,
    startTs: start,
    avgWins: 11,
    avgScore: 60,
  });
});
