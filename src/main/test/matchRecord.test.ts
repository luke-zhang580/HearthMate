import test from 'node:test';
import assert from 'node:assert/strict';
import {
  rematchHistoryFrom,
  rematchCacheHit,
  todayRecordFrom,
  attachMatchRecordKeys,
  matchPageFilterOf,
  matchPagePayload,
  withOptionalHistory,
  oppHasName,
  matchMonthKey,
  matchStreakFrom,
  matchWlOf,
  matchRateFromWl,
  matchFilterKeyOf,
  matchUiRecordKey,
  matchFormatKnown,
  matchesEmptyKey,
  matchesMoreHidden,
  matchesCapVisible,
  matchRowHasNote,
  MATCH_COL_COUNT,
  bgStatsShouldShow,
  bgAvgPlace,
  bgTop4Count,
  bgTop1Count,
  pctOf,
  matchOppNameHits,
  matchRankScore,
  matchNoteHits,
  playsThroughStep,
  countPlaysByCard,
  matchDurationBucket,
} from '../matchRecord';
import { MATCH_RANK_LEGEND_BASE } from '../../shared/matches.js';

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
  assert.equal(matchUiRecordKey({ recordKey: 'k', ts: 1 }), 'k');
  assert.equal(matchUiRecordKey({ sourceKey: 's', ts: 1 }), 'source:s');
  assert.equal(matchUiRecordKey({ ts: 9 }), 'ts:9');
  assert.equal(matchFormatKnown('FT_STANDARD'), true);
  assert.equal(matchFormatKnown('FT_UNKNOWN'), false);
  assert.equal(matchFormatKnown(undefined), false);
  assert.equal(matchesEmptyKey(0), 'matches.empty');
  assert.equal(matchesEmptyKey(3), 'matches.emptyFiltered');
  assert.equal(matchesMoreHidden(10, 20, 10, 10), true);
  assert.equal(matchesCapVisible(25, 20, 25, 25), true);
  assert.equal(matchRowHasNote('  '), false);
  assert.equal(matchRowHasNote('note'), true);
  assert.equal(MATCH_COL_COUNT, 7);
  assert.equal(bgStatsShouldShow(3, ''), true);
  assert.equal(bgStatsShouldShow(3, 'GT_RANKED'), false);
  assert.equal(bgStatsShouldShow(0, 'GT_BATTLEGROUNDS'), false);
  assert.equal(bgStatsShouldShow(2, 'GT_BATTLEGROUNDS_DUO'), true);
  assert.equal(bgAvgPlace(12, 4), 3);
  assert.equal(bgTop4Count([1, 4, 5, undefined]), 2);
  assert.equal(bgTop1Count([1, 1, 3]), 2);
  assert.equal(pctOf(1, 4), 25);
  assert.equal(pctOf(1, 0), 0);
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

test('matchPageFilterOf：透出筛选字段含对手名', () => {
  assert.deepEqual(matchPageFilterOf({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON' }), {
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    result: 'WON',
    oppName: '',
    formatType: '',
    month: '',
    oppClass: '',
    note: '',
    coinPlay: '',
    duration: '',
  });
  assert.equal(matchRankScore({ legend: 120 }), MATCH_RANK_LEGEND_BASE - 120);
  assert.equal(matchRankScore({ league: 1, stars: 2 }), 8);
  assert.equal(matchNoteHits('hello World', 'world'), true);
  assert.equal(matchNoteHits(undefined, 'x'), false);
  assert.equal(matchOppNameHits('Foo#1234', 'foo'), true);
  assert.equal(matchOppNameHits('Foo#1234', 'Bar'), false);
  assert.equal(matchOppNameHits(undefined, ''), true);
  const tl = [
    { side: 'me', cardId: 'A', name: '甲' },
    { side: 'opp', cardId: 'B', name: '乙' },
    { side: 'me', cardId: 'A', name: '甲' },
  ];
  assert.equal(playsThroughStep(tl, 0, 'me').length, 1);
  assert.equal(playsThroughStep(tl, 2, 'me').length, 2);
  assert.equal(playsThroughStep(tl, -1, 'opp').length, 1);
  assert.deepEqual(countPlaysByCard(playsThroughStep(tl, 2, 'me')), [
    { cardId: 'A', name: '甲', count: 2 },
  ]);
  assert.equal(matchDurationBucket(60), 'short');
  assert.equal(matchDurationBucket(300), 'mid');
  assert.equal(matchDurationBucket(901), 'long');
});

test('matchPagePayload：total + 挂 recordKey 的可见行', () => {
  const page = {
    total: 9,
    records: [{ id: 'a' }, { id: 'b' }],
  };
  const visible = [{ id: 'masked-a' }, { id: 'masked-b' }];
  assert.deepEqual(
    matchPagePayload(page, visible, (r) => r.id),
    {
      total: 9,
      records: [
        { id: 'masked-a', recordKey: 'a' },
        { id: 'masked-b', recordKey: 'b' },
      ],
    },
  );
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
  assert.equal(matchRateFromWl(1, 1), 50);
  assert.equal(matchRateFromWl(0, 0), 0);
  assert.equal(
    matchFilterKeyOf({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON' }),
    ['GT_RANKED', 'MAGE', 'WON', '', '', '', '', '', '', ''].join('\0'),
  );
  assert.equal(
    matchFilterKeyOf({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON', oppName: 'A' }),
    ['GT_RANKED', 'MAGE', 'WON', 'A', '', '', '', '', '', ''].join('\0'),
  );
});
