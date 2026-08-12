import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {
  CLOUD_CACHE_TTL_MS,
  CloudStatsService,
  isCacheFresh,
  parseArenaCardStats,
  parseBgHeroStats,
  parseConstructedArchetypes,
  parseConstructedCardStats,
  unwrapCache,
  wrapCache,
} from '../cloudStats';

test('parseBgHeroStats: averagePosition + top1/top4 from placementDistribution', () => {
  const map = parseBgHeroStats({
    heroStats: [
      {
        heroCardId: 'BG_HERO_A',
        averagePosition: 3.42,
        dataPoints: 1000,
        placementDistribution: [
          { rank: 1, percentage: 12.5 },
          { rank: 2, percentage: 14 },
          { rank: 3, percentage: 13 },
          { rank: 4, percentage: 12.5 },
          { rank: 5, percentage: 12 },
        ],
      },
      { heroCardId: '', averagePosition: 4 },
      { notAHero: true },
    ],
  });
  assert.equal(map.size, 1);
  const a = map.get('BG_HERO_A');
  assert.ok(a);
  assert.equal(a!.avgPlace, 3.42);
  assert.equal(a!.n, 1000);
  assert.equal(a!.top1, 12.5);
  assert.equal(a!.top4, 52);
});

test('parseArenaCardStats: drawnWr / deckWr / pickRate 百分比', () => {
  const map = parseArenaCardStats(
    {
      stats: [
        {
          cardId: 'CS2_029',
          stats: {
            drawn: 100,
            drawnThenWin: 55,
            decksWithCard: 200,
            decksWithCardThenWin: 110,
          },
        },
        {
          cardId: 'EX1_294',
          stats: { drawn: 0, drawnThenWin: 0, decksWithCard: 50, decksWithCardThenWin: 25 },
        },
      ],
    },
    {
      stats: [
        { cardId: 'CS2_029', statsByWins: { '0': { offered: 80, picked: 20 } } },
        { cardId: 'EX1_294', statsByWins: { '0': { offered: 40, picked: 10 } } },
      ],
    },
  );
  assert.equal(map.get('CS2_029')?.drawnWr, 55);
  assert.equal(map.get('CS2_029')?.deckWr, 55);
  assert.equal(map.get('CS2_029')?.pickRate, 25);
  assert.equal(map.get('EX1_294')?.drawnWr, undefined);
  assert.equal(map.get('EX1_294')?.deckWr, 50);
  assert.equal(map.get('EX1_294')?.pickRate, 25);
});

test('parseConstructedArchetypes: winrate 0–1 → 0–100', () => {
  const map = parseConstructedArchetypes({
    archetypeStats: [
      { name: 'pure-paladin', winrate: 0.55, totalGames: 1200 },
      { name: 'tempo-mage', winrate: 48, totalGames: 80 },
      { name: '', winrate: 0.5, totalGames: 1 },
    ],
  });
  assert.equal(map.size, 2);
  assert.equal(map.get('pure-paladin')?.wr, 55);
  assert.equal(map.get('pure-paladin')?.n, 1200);
  assert.equal(map.get('tempo-mage')?.wr, 48);
});

test('parseConstructedCardStats: 多原型加权合并为 meta 形状', () => {
  const cards = parseConstructedCardStats([
    [
      {
        cardId: 'CS2_029',
        drawn: 100,
        drawnThenWin: 60,
        drawnBeforeMulligan: 50,
        keptInMulligan: 30,
        inHandAfterMulligan: 40,
        inHandAfterMulliganThenWin: 22,
      },
    ],
    [
      {
        cardId: 'CS2_029',
        drawn: 100,
        drawnThenWin: 40,
        drawnBeforeMulligan: 50,
        keptInMulligan: 20,
        inHandAfterMulligan: 40,
        inHandAfterMulliganThenWin: 18,
      },
      {
        cardId: 'EX1_294',
        drawn: 80,
        drawnThenWin: 40,
        drawnBeforeMulligan: 20,
        keptInMulligan: 10,
        inHandAfterMulligan: 16,
        inHandAfterMulliganThenWin: 8,
      },
    ],
  ]);
  assert.equal(cards.CS2_029?.wr, 50);
  assert.equal(cards.CS2_029?.mullKeep, 50);
  assert.equal(cards.CS2_029?.mullWr, 50);
  assert.equal(cards.EX1_294?.wr, 50);
  assert.equal(cards.EX1_294?.mullKeep, 50);
  assert.equal(cards.EX1_294?.mullWr, 50);
});

test('cache TTL: isCacheFresh / wrap / unwrap', () => {
  const now = 1_700_000_000_000;
  assert.equal(isCacheFresh(now - 1000, now), true);
  assert.equal(isCacheFresh(now - CLOUD_CACHE_TTL_MS - 1, now), false);
  const wrapped = wrapCache({ ok: 1 }, now - 1000);
  assert.deepEqual(unwrapCache(wrapped, now), { ok: 1 });
  assert.equal(unwrapCache(wrapped, now + CLOUD_CACHE_TTL_MS), null);
  assert.equal(unwrapCache({ fetchedAt: 'bad' }, now), null);
});

test('CloudStatsService：关闭开关全部返回 null', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-'));
  let fetches = 0;
  const svc = new CloudStatsService(dir, {
    enabled: false,
    fetchFn: async () => {
      fetches++;
      return new Response('{}', { status: 200 });
    },
  });
  assert.equal(await svc.bgHeroStats(), null);
  assert.equal(await svc.arenaCardStats(), null);
  assert.equal(await svc.constructedArchetypes(), null);
  assert.equal(fetches, 0);
});

test('CloudStatsService：注入 fetch + 磁盘缓存 TTL + 映射', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-'));
  let now = 1_000_000;
  let hits = 0;
  const heroPayload = {
    heroStats: [
      {
        heroCardId: 'BG_X',
        averagePosition: 4.1,
        dataPoints: 50,
        placementDistribution: [
          { rank: 1, percentage: 10 },
          { rank: 2, percentage: 10 },
          { rank: 3, percentage: 10 },
          { rank: 4, percentage: 10 },
        ],
      },
    ],
  };
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) => {
      hits++;
      if (url.includes('hero-stats')) {
        return new Response(JSON.stringify(heroPayload), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return new Response('{}', { status: 200 });
    },
  });

  const map1 = await svc.bgHeroStats();
  assert.ok(map1);
  assert.equal(map1!.get('BG_X')?.avgPlace, 4.1);
  assert.equal(map1!.get('BG_X')?.top4, 40);
  assert.equal(map1!.get('BG_X')?.top1, 10);
  assert.equal(hits, 1);

  // 缓存命中，不再请求网络
  const map2 = await svc.bgHeroStats();
  assert.ok(map2);
  assert.equal(hits, 1);

  // TTL 过期后重新拉取
  now += CLOUD_CACHE_TTL_MS + 1;
  const map3 = await svc.bgHeroStats();
  assert.ok(map3);
  assert.equal(hits, 2);
});

test('CloudStatsService：gzip body 兜底解压', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-'));
  const payload = {
    archetypeStats: [{ name: 'zoo-warlock', winrate: 0.52, totalGames: 9 }],
  };
  const gz = zlib.gzipSync(Buffer.from(JSON.stringify(payload), 'utf8'));
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async () =>
      new Response(gz, {
        status: 200,
        headers: { 'Content-Type': 'application/octet-stream' },
      }),
  });
  const map = await svc.constructedArchetypes();
  assert.ok(map);
  assert.equal(map!.get('zoo-warlock')?.wr, 52);
  assert.equal(map!.get('zoo-warlock')?.n, 9);
});

test('parseBgHeroStats / parseArenaCardStats: 空/损坏输入返回空 Map', () => {
  assert.equal(parseBgHeroStats(null).size, 0);
  assert.equal(parseBgHeroStats({}).size, 0);
  assert.equal(parseArenaCardStats(null).size, 0);
  assert.equal(parseArenaCardStats({ stats: 'nope' }).size, 0);
  assert.equal(parseConstructedArchetypes(null).size, 0);
  assert.deepEqual(parseConstructedCardStats([]), {});
});
