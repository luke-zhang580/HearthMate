import test from 'node:test';
import assert from 'node:assert/strict';
import { sessionRecapFrom } from '../sessionRecap';

test('sessionRecapFrom：只计今日 W/L/平局与战棋场均', () => {
  const now = new Date(2026, 7, 19, 15, 0, 0).getTime();
  const rec = sessionRecapFrom(
    [
      { ts: now - 3600_000, result: 'WON' },
      { ts: now - 1800_000, result: 'LOST' },
      { ts: now - 600_000, result: 'WON', bgPlace: 2 },
      { ts: now - 300_000, result: 'TIED', bgPlace: 4 },
      { ts: now - 86_400_000 * 2, result: 'WON' },
    ],
    now,
  );
  assert.equal(rec.wins, 2);
  assert.equal(rec.losses, 1);
  assert.equal(rec.tied, 1);
  assert.equal(rec.bgGames, 2);
  assert.equal(rec.bgAvgPlace, 3);
  assert.deepEqual(rec.bgPlaces, [0, 1, 0, 1, 0, 0, 0, 0]);
  assert.equal(rec.bgTop1, 0);
  assert.equal(rec.bgTop4, 2);
  assert.equal(rec.streak, undefined);
});

test('sessionRecapFrom：段位差取今日首末有 rating 的局', () => {
  const now = new Date(2026, 7, 19, 18, 0, 0).getTime();
  const rec = sessionRecapFrom(
    [
      { ts: now - 3000, result: 'WON', bgPlace: 1, bgRating: 6000 },
      { ts: now - 1000, result: 'LOST', bgPlace: 8, bgRating: 5920 },
    ],
    now,
  );
  assert.equal(rec.bgRatingDelta, -80);
  assert.equal(rec.bgTop1, 1);
  assert.equal(rec.bgPlaces?.[7], 1);
});

test('sessionRecapFrom：连胜按今日最新结果计', () => {
  const now = new Date(2026, 7, 19, 18, 0, 0).getTime();
  const rec = sessionRecapFrom(
    [
      { ts: now - 3000, result: 'WON' },
      { ts: now - 2000, result: 'WON' },
      { ts: now - 1000, result: 'WON' },
    ],
    now,
  );
  assert.deepEqual(rec.streak, { result: 'WON', count: 3 });
});
