import test from 'node:test';
import assert from 'node:assert/strict';
import { computeArenaSeason, type ArenaSeasonDeps } from '../mainArenaSeason';
import type { ArenaRun } from '../arenaStore';
import type { ArenaCardCloudStat } from '../cloudStats';

const DAY = 24 * 3600_000;
const now = Date.parse('2026-09-09T12:00:00Z');

const cards: Record<string, { name: string; cost: number; type?: string; cardClass?: string }> = {
  HERO_08: { name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  CS2_029: { name: 'Fireball', cost: 4, type: 'SPELL' },
  EX1_116: { name: 'Leeroy', cost: 5, type: 'MINION' },
};

function deps(runs: ArenaRun[], matches: ArenaSeasonDeps['matches'] = []): ArenaSeasonDeps {
  const global = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { drawnWr: 60, drawnN: 5000, deckWr: 58, deckN: 5000 }],
    ['EX1_116', { drawnWr: 50, drawnN: 5000, deckWr: 50, deckN: 5000 }],
  ]);
  return {
    runs,
    matches,
    now,
    patchStartMs: now - 10 * DAY,
    cardsDb: {
      get: (id: string) => {
        const c = cards[id];
        return c
          ? ({ id, dbfId: 1, ...c } as ReturnType<ArenaSeasonDeps['cardsDb']['get']>)
          : undefined;
      },
      getRootCardId: (id: string) => id,
      firestoneRelatedIds: () => [],
    },
    arenaStatMaps: () => ({
      normal: { global, byClass: new Map() },
      underground: { global: null, byClass: new Map() },
    }),
    cloudArenaCards: global,
    cloudArenaUgCards: null,
    classOverviewNormal: null,
    classOverviewUg: null,
  };
}

test('computeArenaSeason：无轮次不下发；窗口内轮次按战绩时间窗计 W/L 并含评分', () => {
  assert.equal(computeArenaSeason(deps([])), undefined);
  const runs: ArenaRun[] = [
    // 窗口外（补丁日之前）：不计
    { id: 'old', startTs: now - 20 * DAY, picks: [], done: true, mode: 'normal' },
    {
      id: 'r1',
      startTs: now - 5 * DAY,
      heroCardId: 'HERO_08',
      picks: [
        { cardId: 'CS2_029', name: 'Fireball' },
        { cardId: 'EX1_116', name: 'Leeroy' },
      ],
      done: true,
      mode: 'normal',
    },
    { id: 'r2', startTs: now - 1 * DAY, heroCardId: 'HERO_08', picks: [], mode: 'normal' },
  ];
  const matches = [
    { ts: now - 5 * DAY + 1000, gameType: 'GT_ARENA', result: 'WON' },
    { ts: now - 5 * DAY + 2000, gameType: 'GT_ARENA', result: 'WON' },
    { ts: now - 5 * DAY + 3000, gameType: 'GT_ARENA', result: 'LOST' },
    // 非竞技场对局不计
    { ts: now - 5 * DAY + 4000, gameType: 'GT_RANKED', result: 'LOST' },
    { ts: now - 1 * DAY + 1000, gameType: 'GT_ARENA', result: 'WON' },
  ];
  const recap = computeArenaSeason(deps(runs, matches));
  assert.ok(recap);
  assert.equal(recap.games, 2);
  assert.equal(recap.wins, 3);
  assert.equal(recap.losses, 1);
  assert.equal(recap.startTs, now - 10 * DAY);
  assert.equal(recap.avgWins, 2, '只按已结束轮次平均');
  assert.equal(typeof recap.avgScore, 'number', '有云表时给出评分');
});

test('computeArenaSeason：同一输入两次计算结果相同（可安全按 arenaRevision 记忆化）', () => {
  const runs: ArenaRun[] = [
    { id: 'r1', startTs: now - 2 * DAY, heroCardId: 'HERO_08', picks: [], done: true },
  ];
  const d = deps(runs, [{ ts: now - 2 * DAY + 1, gameType: 'GT_ARENA', result: 'LOST' }]);
  assert.deepEqual(computeArenaSeason(d), computeArenaSeason(d));
  assert.equal(computeArenaSeason(d)?.losses, 1);
});
