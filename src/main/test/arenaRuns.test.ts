import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ArenaStore } from '../arenaStore';
import {
  arenaRunsMemoKey,
  arenaRunsView,
  arenaSeasonClock,
  type ArenaRunsCtx,
} from '../arenaRuns';
import type { ArenaCardCloudStat } from '../cloudStats';

type Match = { ts: number; gameType: string; result: string };

const cards: Record<string, { name: string; cost: number; type: string; cardClass?: string }> = {
  CS2_029: { name: 'Fireball', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
  EX1_116: { name: 'Leeroy', cost: 5, type: 'MINION', cardClass: 'NEUTRAL' },
  HERO_08: { name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
};

function makeCtx(
  store: ArenaStore,
  matches: Match[],
  cloud: Map<string, ArenaCardCloudStat> | null,
  patchStartMs?: number,
): ArenaRunsCtx {
  return {
    arenaStore: store,
    matches: { list: () => matches },
    cardsDb: {
      locale: 'enUS',
      count: 3,
      status: 'ready',
      get: (id: string) => cards[id],
      getRootCardId: (id: string) => id,
      firestoneRelatedIds: () => [],
    },
    cloudArenaCards: cloud,
    cloudArenaUgCards: null,
    cloudArenaClassNormal: new Map(),
    cloudArenaClassUg: new Map(),
    cloudArenaClassOverviewNormal: null,
    cloudArenaClassOverviewUg: null,
    arenaPatchStartMs: patchStartMs,
    arenaRevision: 0,
    matchesRevision: 0,
    arenaRunsMemo: null,
    arenaRunScoreCache: new Map(),
  } as unknown as ArenaRunsCtx;
}

function seedStore(): { store: ArenaStore; a: string; b: string } {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-runs-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:a', 100);
  store.setHero('HERO_08');
  store.addPick('CS2_029', 'Fireball');
  const b = store.beginRun('draft:b', 200);
  store.addPick('EX1_116', 'Leeroy');
  return { store, a: a.id, b: b.id };
}

test('arenaRunsView：战绩按轮次窗口分组、评分与赛季摘要（A-05 / A-30）', () => {
  const { store, a, b } = seedStore();
  const matches: Match[] = [
    { ts: 150, gameType: 'GT_ARENA', result: 'WON' },
    { ts: 160, gameType: 'GT_ARENA', result: 'LOST' },
    { ts: 170, gameType: 'GT_RANKED', result: 'WON' },
    { ts: 250, gameType: 'GT_UNDERGROUND_ARENA', result: 'WON' },
    { ts: 50, gameType: 'GT_ARENA', result: 'WON' },
  ];
  const cloud = new Map<string, ArenaCardCloudStat>([['CS2_029', { deckWr: 60, deckN: 500 }]]);
  const ctx = makeCtx(store, matches, cloud, 50);
  const { rows, season } = arenaRunsView(ctx, 10_000_000);
  assert.deepEqual(
    rows.map((r) => r.id),
    [a, b],
    '按 startTs 升序（IPC 侧再倒序）',
  );
  const ra = rows[0]!;
  const rb = rows[1]!;
  assert.equal(ra.heroName, 'Jaina');
  assert.equal(ra.wins, 1);
  assert.equal(ra.losses, 1);
  assert.equal(ra.picks[0]?.wr, 60);
  assert.equal(ra.score, ra.picks[0]?.rankScore);
  assert.equal(ra.refCards, undefined, '已结束轮不给参考榜');
  assert.equal(rb.wins, 1);
  assert.equal(rb.losses, 0);
  assert.equal(rb.statsMode, undefined, '推断为地下城但无地下表：不交叉回退');
  assert.equal(season.games, 2);
  assert.equal(season.wins, 2);
  assert.equal(season.losses, 1);
  assert.equal(season.startTs, 50);
  assert.equal(season.avgWins, 1);
  assert.equal(season.avgScore, ra.score);
  store.dispose();
});

test('arenaRunsView：同修订返回同一引用；修订变化只重算输入变化的轮次', () => {
  const { store, a, b } = seedStore();
  const cloud = new Map<string, ArenaCardCloudStat>([['CS2_029', { deckWr: 60, deckN: 500 }]]);
  const ctx = makeCtx(store, [], cloud, 50);
  const first = arenaRunsView(ctx, 10_000_000);
  const again = arenaRunsView(ctx, 10_000_000);
  assert.equal(again.rows, first.rows);
  assert.equal(again.season, first.season);
  const cacheA = ctx.arenaRunScoreCache.get(a);
  const cacheB = ctx.arenaRunScoreCache.get(b);
  assert.ok(cacheA && cacheB);
  // 只改当前轮的 picks：a 的评分缓存原样复用，b 重算
  store.addPick('CS2_029', 'Fireball');
  ctx.arenaRevision++;
  const next = arenaRunsView(ctx, 10_000_000);
  assert.notEqual(next.rows, first.rows);
  assert.equal(ctx.arenaRunScoreCache.get(a), cacheA);
  assert.notEqual(ctx.arenaRunScoreCache.get(b), cacheB);
  assert.equal(next.rows[1]?.picks.length, 2);
  // 云表整体替换：键变化
  const key1 = arenaRunsMemoKey(ctx);
  ctx.cloudArenaCards = new Map(cloud);
  assert.notEqual(arenaRunsMemoKey(ctx), key1);
  // 删除已结束轮：其评分缓��被回收
  assert.equal(store.clearCompletedRuns(), 1);
  ctx.arenaRevision++;
  arenaRunsView(ctx, 10_000_000);
  assert.equal(ctx.arenaRunScoreCache.has(a), false);
  assert.equal(ctx.arenaRunScoreCache.has(b), true);
  store.dispose();
});

test('get-arena-runs：下发列表走 arenaRunsInSeason，与赛季摘要同一窗口', () => {
  const ipc = fs.readFileSync(
    path.resolve(__dirname, '../../../src/main/mainIpcHandlers.ts'),
    'utf8',
  );
  assert.match(ipc, /arenaRunsInSeason\(/);
  assert.match(ipc, /const \{ rows, season \} = arenaRunsView\(host\.ctx\)/);
  assert.match(ipc, /arenaRunsInSeason\(rows, season\.startTs\)/);
  const renderer = fs.readFileSync(
    path.resolve(__dirname, '../../../src/renderer/src/appArena.ts'),
    'utf8',
  );
  assert.match(renderer, /arenaRunsInSeason\(arenaCache,/);
});

test('arenaRunsView：无补丁日时 30 天窗口按小时对齐，同一小时内摘要引用稳定', () => {
  const { store } = seedStore();
  const ctx = makeCtx(store, [], null);
  assert.equal(arenaSeasonClock(3_600_000 * 5 + 1234), 3_600_000 * 5);
  const now = 3_600_000 * 24 * 40;
  const s1 = arenaRunsView(ctx, now).season;
  const s2 = arenaRunsView(ctx, now + 1500).season;
  assert.equal(s2, s1, '同一小时内不得产生新对象（否则整份 state 每帧重发）');
  assert.equal(s1.startTs, arenaSeasonClock(now) - 30 * 24 * 60 * 60 * 1000);
  const s3 = arenaRunsView(ctx, now + 3_600_000).season;
  assert.notEqual(s3, s1);
  store.dispose();
});
