import test from 'node:test';
import assert from 'node:assert/strict';
import {
  bgLeaderboardUrl,
  lookupOppMmr,
  matchLeaderboardName,
  parseBgLeaderboardRows,
} from '../bgLeaderboard';

test('parseBgLeaderboardRows：非法丢弃', () => {
  assert.deepEqual(parseBgLeaderboardRows(null), []);
  const rows = parseBgLeaderboardRows({
    leaderboard: {
      rows: [
        { accountid: 'A#1', rating: 12000, rank: 3 },
        { accountid: '', rating: 1 },
        { accountid: 'B#2', rating: 'x' },
      ],
    },
  });
  assert.equal(rows.length, 1);
  assert.equal(rows[0]?.rating, 12000);
  assert.equal(rows[0]?.rank, 3);
});

test('matchLeaderboardName / lookupOppMmr', () => {
  const rows = [
    { name: 'Foo#1234', rating: 9000, rank: 10 },
    { name: 'Bar#1', rating: 8000 },
  ];
  assert.equal(matchLeaderboardName(rows, 'Foo#1234')?.rating, 9000);
  assert.equal(matchLeaderboardName(rows, 'foo#1234')?.rating, 9000);
  assert.equal(matchLeaderboardName(rows, 'foo'), undefined);
  assert.equal(matchLeaderboardName(rows, 'Foo#1'), undefined);
  assert.equal(lookupOppMmr(rows, ['Foo#1234', 'Nope', 'Bar']).length, 1);
  assert.ok(bgLeaderboardUrl('US', 1).includes('region=US'));
});
