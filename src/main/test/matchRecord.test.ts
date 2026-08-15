import test from 'node:test';
import assert from 'node:assert/strict';
import { rematchHistoryFrom, rematchCacheHit, todayRecordFrom, attachMatchRecordKeys, matchPageFilterOf, matchPagePayload, withOptionalHistory, oppHasName, matchMonthKey, matchStreakFrom, matchWlOf } from '../matchRecord';

test('rematchHistoryFrom：精确对手名；平局不计；0-0 不返回', () => {
  const matches = [
    { oppName: 'A#1', result: 'WON' },
    { oppName: 'A#1', result: 'LOST' },
    { oppName: 'A#1', result: 'TIED' },
    { oppName: 'B#2', result: 'WON' },
  ];
  assert.deepEqual(rematchHistoryFrom(matches, 'A#1'), { wins: 1, losses: 1 });
  assert.deepEqual(rematchHistoryFrom(matches, 'B#2'), { wins: 1, losses: 0 });
  assert.equal(rematchHistoryFrom(matches, 'C#3'), undefined);
  assert.equal(rematchHistoryFrom([], 'A#1'), undefined);
});

test('rematchCacheHit：同名命中缓存', () => {
  const cache = { name: 'A#1', history: { wins: 1, losses: 0 } };
  assert.equal(rematchCacheHit(cache, 'A#1'), true);
  assert.equal(rematchCacheHit(cache, 'B#2'), false);
  assert.equal(rematchCacheHit(null, 'A#1'), false);
});

test('withOptionalHistory：有战绩才展开 history', () => {
  const opp = { name: 'A#1' };
  assert.equal(withOptionalHistory(opp, undefined), opp);
  assert.deepEqual(withOptionalHistory(opp, { wins: 2, losses: 1 }), {
    name: 'A#1',
    history: { wins: 2, losses: 1 },
  });
  assert.equal(oppHasName('A#1'), true);
  assert.equal(oppHasName(''), false);
  assert.equal(oppHasName(undefined), false);
});

test('todayRecordFrom：只计本地日历日的胜负', () => {
  const noon = new Date(2026, 7, 15, 12, 0, 0).getTime();
  const matches = [
    { ts: new Date(2026, 7, 14, 23, 59, 0).getTime(), result: 'WON' },
    { ts: new Date(2026, 7, 15, 0, 0, 0).getTime(), result: 'WON' },
    { ts: new Date(2026, 7, 15, 18, 0, 0).getTime(), result: 'LOST' },
    { ts: new Date(2026, 7, 15, 19, 0, 0).getTime(), result: 'TIED' },
  ];
  assert.deepEqual(todayRecordFrom(matches, noon), { w: 1, l: 1 });
  assert.deepEqual(todayRecordFrom([], noon), { w: 0, l: 0 });
});

test('attachMatchRecordKeys：按原列表下标挂 recordKey', () => {
  const originals = [{ id: 'a' }, { id: 'b' }];
  const visible = [{ id: 'masked-a' }, { id: 'masked-b' }];
  assert.deepEqual(
    attachMatchRecordKeys(visible, originals, (r) => r.id),
    [
      { id: 'masked-a', recordKey: 'a' },
      { id: 'masked-b', recordKey: 'b' },
    ],
  );
});

test('matchPageFilterOf：只透出筛选三字段', () => {
  assert.deepEqual(matchPageFilterOf({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON' }), {
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    result: 'WON',
  });
});

test('matchPagePayload：total + 挂 recordKey 的可见行', () => {
  const page = {
    total: 9,
    records: [{ id: 'a' }, { id: 'b' }],
  };
  const visible = [{ id: 'masked-a' }, { id: 'masked-b' }];
  assert.deepEqual(matchPagePayload(page, visible, (r) => r.id), {
    total: 9,
    records: [
      { id: 'masked-a', recordKey: 'a' },
      { id: 'masked-b', recordKey: 'b' },
    ],
  });
  assert.equal(matchMonthKey(new Date(2026, 7, 15).getTime()), '2026-08');
  assert.deepEqual(
    matchStreakFrom([
      { ts: 3, result: 'WON' },
      { ts: 2, result: 'WON' },
      { ts: 1, result: 'LOST' },
    ]),
    { result: 'WON', count: 2 },
  );
  assert.equal(matchStreakFrom([{ ts: 1, result: 'TIED' }]), undefined);
  assert.deepEqual(matchWlOf([{ result: 'WON' }, { result: 'LOST' }, { result: 'TIED' }]), {
    w: 1,
    l: 1,
    tied: 1,
    decided: 2,
    total: 3,
    rate: 50,
  });
});
