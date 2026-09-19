import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {
  arenaEndpointSupportsContext,
  CLOUD_RETRY_MAX_MS,
  CLOUD_STATS_RETRY_MS,
  CONSTRUCTED_MIN_CARD_SAMPLE,
  constructedCacheSliceKey,
  earliestSourceUpdatedAt,
  isCacheFresh,
  isValidArenaMatchPayload,
  isValidBgHeroPayload,
  isValidConstructedOverviewPayload,
  mergeConstructedSliceFallback,
  normalizeArenaStatContext,
  parseArenaCardStats,
  parseArenaClassStats,
  parseArenaDiscoverPool,
  parseBgHeroStats,
  parseConstructedArchetypes,
  parseConstructedCardStats,
  payloadSourceUpdatedAt,
  pickConstructedSliceRows,
  selectConstructedArchetypesToLoad,
  winrateScaleOf,
  wrapCache,
} from '../cloudParse';
import {
  appendQueryIfBare,
  fillEndpointTemplate,
  firestoneUrlToCloudPath,
} from '../cloudEndpoints';
import {
  ARENA_MIN_WR_SAMPLE,
  CLOUD_CACHE_TTL_MS,
  CLOUD_DECK_REFRESH_MS,
  cloudRetryBackoffMs,
  cloudStartupDelayMs,
  CloudStatsService,
  DEFAULT_CLOUD_ENDPOINTS,
  loadCloudEndpointsConfig,
  cloudEndpointsFromFirestonePack,
  mergeCloudEndpoints,
  arenaClassWinrate,
  arenaClassLadderOf,
  constructedDeckCardIds,
  constructedMulliganSliceFrom,
  constructedCloudFormat,
  buildConstructedRefreshKey,
  constructedRefreshIdentityKey,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  cloudMapIfNonEmpty,
  cloudMapSize,
  cloudStatsShouldEnable,
  CLOUD_CACHE_PRUNE_AGE_MS,
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  cloudArchetypesRecord,
  cloudConstructedView,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudSliceFromSettings,
  resolveArenaCloudSlice,
  topArenaCardsForClass,
  type ArenaCardCloudStat,
} from '../cloudStats';

test('payloadSourceUpdatedAt: 数据源时间与本地抓取时间可独立解析', () => {
  assert.equal(
    payloadSourceUpdatedAt({ lastUpdated: '2026-08-01T12:00:00.000Z' }),
    Date.parse('2026-08-01T12:00:00.000Z'),
  );
  assert.equal(payloadSourceUpdatedAt({ lastUpdated: 1_700_000_000 }), 1_700_000_000_000);
  assert.equal(payloadSourceUpdatedAt({}), undefined);
  assert.equal(earliestSourceUpdatedAt(undefined, 50, 20, undefined), 20);
  assert.equal(earliestSourceUpdatedAt(undefined, undefined), undefined);
});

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

test('parseBgHeroStats: 缺 placementDistribution 时 top1/top4 为 undefined', () => {
  const map = parseBgHeroStats({
    heroStats: [{ heroCardId: 'BG_NO_DIST', averagePosition: 4.1, dataPoints: 10 }],
  });
  const row = map.get('BG_NO_DIST');
  assert.ok(row);
  assert.equal(row!.avgPlace, 4.1);
  assert.equal(row!.top1, undefined);
  assert.equal(row!.top4, undefined);
  assert.equal('top1' in row!, false);
  assert.equal('top4' in row!, false);
});

test('parseBgHeroStats: 畸形 pct（负数/超100/NaN/字符串）被过滤', () => {
  const map = parseBgHeroStats({
    heroStats: [
      {
        heroCardId: 'BG_BAD_PCT',
        averagePosition: 3,
        dataPoints: 8,
        placementDistribution: [
          { rank: 1, percentage: -1 },
          { rank: 2, percentage: 101 },
          { rank: 3, percentage: Number.NaN },
          { rank: 4, percentage: '12' },
          { rank: 1, percentage: 9 },
          { rank: 2, percentage: 11 },
        ],
      },
    ],
  });
  const row = map.get('BG_BAD_PCT');
  assert.ok(row);
  assert.equal(row!.top1, 9);
  assert.equal(row!.top4, 20);
});

test('cloudRetryBackoffMs: 指数序列封顶 30 分钟', () => {
  assert.equal(cloudRetryBackoffMs(0), CLOUD_STATS_RETRY_MS);
  assert.equal(cloudRetryBackoffMs(1), CLOUD_STATS_RETRY_MS * 2);
  assert.equal(cloudRetryBackoffMs(2), CLOUD_STATS_RETRY_MS * 4);
  assert.equal(cloudRetryBackoffMs(9), CLOUD_RETRY_MAX_MS);
  assert.equal(cloudRetryBackoffMs(-3), CLOUD_STATS_RETRY_MS);
  assert.equal(CLOUD_RETRY_MAX_MS, 30 * 60 * 1000);
});

test('cloudStartupDelayMs: TTL 感知首刷延迟', () => {
  assert.equal(cloudStartupDelayMs(undefined), 0);
  assert.equal(cloudStartupDelayMs(-1), 0);
  assert.equal(cloudStartupDelayMs(CLOUD_CACHE_TTL_MS + 1), 0);
  assert.equal(cloudStartupDelayMs(0), CLOUD_CACHE_TTL_MS);
  assert.equal(cloudStartupDelayMs(CLOUD_CACHE_TTL_MS - 60_000), 60_000);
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
  assert.equal(map.get('CS2_029')?.drawnN, 100);
  assert.equal(map.get('CS2_029')?.deckWr, 55);
  assert.equal(map.get('CS2_029')?.deckN, 200);
  assert.equal(map.get('CS2_029')?.pickRate, 25);
  assert.equal(map.get('CS2_029')?.offeredN, 80);
  assert.equal(map.get('CS2_029')?.pickedN, 20);
  assert.equal(map.get('EX1_294')?.drawnWr, undefined);
  assert.equal(map.get('EX1_294')?.deckWr, 50);
  assert.equal(map.get('EX1_294')?.pickRate, 25);
});

test('parseArenaCardStats：draft 与 match 的 CORE_ 错位仍能挂选率；0 胜档 + 6 胜档', () => {
  const map = parseArenaCardStats(
    {
      stats: [
        {
          cardId: 'CS2_029',
          stats: {
            drawn: 40,
            drawnThenWin: 20,
            decksWithCard: 80,
            decksWithCardThenWin: 44,
            played: 30,
            playedThenWin: 18,
          },
        },
      ],
    },
    {
      stats: [
        {
          cardId: 'CORE_CS2_029',
          statsByWins: {
            '0': { offered: 10, picked: 4 },
            '6': { offered: 10, picked: 6 },
          },
        },
      ],
    },
  );
  assert.equal(map.get('CS2_029')?.pickRate, 40);
  assert.equal(map.get('CS2_029')?.offeredN, 10);
  assert.equal(map.get('CS2_029')?.pickRateHighWins, 60);
  assert.equal(map.get('CS2_029')?.playedWr, 60);
  assert.equal(map.get('CS2_029')?.playedN, 30);
});

test('parseArenaClassStats：同职业多英雄技能按场次合并', () => {
  const map = parseArenaClassStats({
    stats: [
      { playerClass: 'mage', playerHeroPower: 'HERO_08bp', totalGames: 100, totalsWins: 56 },
      { playerClass: 'mage', playerHeroPower: 'HERO_08ebp', totalGames: 50, totalsWins: 30 },
      { playerClass: 'warrior', totalGames: 10, totalsWins: 3 },
    ],
  });
  assert.equal(map.get('mage')?.games, 150);
  assert.ok(Math.abs((map.get('mage')?.wr ?? 0) - 8600 / 150) < 1e-6);
  assert.ok((arenaClassWinrate(map, 'MAGE') ?? 0) > 50);
  const ladder = arenaClassLadderOf(map);
  assert.equal(ladder[0]?.playerClass, 'mage');
  assert.equal(ladder.length, 2);
});

test('parseConstructedArchetypes: winrate 单位按整份 payload 判定（D-14）', () => {
  // 整份都是 0–1 → 视为比例，统一 ×100
  const fraction = parseConstructedArchetypes({
    archetypeStats: [
      { name: 'pure-paladin', winrate: 0.55, totalGames: 1200 },
      { name: 'tempo-mage', winrate: 0.48, totalGames: 80 },
      { name: '', winrate: 0.5, totalGames: 1 },
    ],
  });
  assert.equal(fraction.size, 2);
  assert.equal(fraction.get('pure-paladin')?.wr, 55);
  assert.equal(fraction.get('pure-paladin')?.n, 1200);
  assert.equal(fraction.get('tempo-mage')?.wr, 48);

  // 出现 >1 的值 → 整份视为已是百分比；0.6 不再被逐行启发式乘成 60
  const percent = parseConstructedArchetypes({
    archetypeStats: [
      { name: 'big', winrate: 52.5, totalGames: 900 },
      { name: 'fringe', winrate: 0.6, totalGames: 500 },
      { name: 'nan-games', winrate: 50, totalGames: Number.NaN },
    ],
  });
  assert.equal(percent.get('big')?.wr, 52.5);
  assert.equal(percent.get('fringe')?.wr, 0.6);
  assert.equal(percent.get('nan-games')?.n, 0, 'totalGames 放行 NaN 会渲染成 NaN 场');
});

test('winrateScaleOf：空表 / 全无效回退为恒等', () => {
  assert.equal(winrateScaleOf([])(0.5), 0.5);
  assert.equal(winrateScaleOf([undefined, Number.NaN])(0.5), 0.5);
  assert.equal(winrateScaleOf([0.5, 0.6])(0.5), 50);
  assert.equal(winrateScaleOf([0.5, 60])(0.5), 0.5);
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
        drawnBeforeMulligan: 40,
        keptInMulligan: 20,
        inHandAfterMulligan: 40,
        inHandAfterMulliganThenWin: 20,
      },
    ],
  ]);
  assert.equal(cards.CS2_029?.wr, 50);
  assert.equal(cards.CS2_029?.mullKeep, 50);
  assert.equal(cards.CS2_029?.mullWr, 50);
  assert.equal(cards.CS2_029?.wrN, 200);
  assert.equal(cards.CS2_029?.mullKeepN, 100);
  assert.equal(cards.CS2_029?.mullWrN, 80);
  assert.equal(cards.CS2_029?.wrReliable, true);
  assert.equal(cards.EX1_294?.wr, 50);
  assert.equal(cards.EX1_294?.mullKeep, 50);
  assert.equal(cards.EX1_294?.mullWr, 50);
});

test('parseConstructedCardStats: 低样本保留分母/可靠性，但不输出确定比例', () => {
  const cards = parseConstructedCardStats([
    [
      {
        cardId: 'TINY',
        drawn: CONSTRUCTED_MIN_CARD_SAMPLE - 1,
        drawnThenWin: CONSTRUCTED_MIN_CARD_SAMPLE - 1,
        drawnBeforeMulligan: 1,
        keptInMulligan: 1,
        inHandAfterMulligan: 1,
        inHandAfterMulliganThenWin: 1,
      },
    ],
  ]);
  assert.equal(cards.TINY.wrN, CONSTRUCTED_MIN_CARD_SAMPLE - 1);
  assert.equal(cards.TINY.mullKeepN, 1);
  assert.equal(cards.TINY.mullWrN, 1);
  assert.equal(cards.TINY.wrReliable, false);
  assert.equal(cards.TINY.mullKeepReliable, false);
  assert.equal(cards.TINY.mullWrReliable, false);
  assert.equal(cards.TINY.wr, undefined);
  assert.equal(cards.TINY.mullKeep, undefined);
  assert.equal(cards.TINY.mullWr, undefined);
});

test('cache TTL: isCacheFresh / wrap', () => {
  const now = 1_700_000_000_000;
  assert.equal(isCacheFresh(now - 1000, now), true);
  assert.equal(isCacheFresh(now - CLOUD_CACHE_TTL_MS - 1, now), false);
  assert.equal(isCacheFresh(now + 1, now), false);
  assert.deepEqual(wrapCache({ ok: 1 }, now - 1000), { fetchedAt: now - 1000, data: { ok: 1 } });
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

test('CloudStatsService.oldestCacheAgeMs：只统计当前切片键，忽略废弃文件', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-age-'));
  const now = 2_000_000_000_000;
  const svc = new CloudStatsService(dir, { now: () => now, enabled: true });
  assert.equal(await svc.oldestCacheAgeMs(), undefined);
  await svc.writeCache('bg-hero-stats-mmr-100-last-patch', { ok: true }, now - 1_000);
  await svc.writeCache(
    'constructed-archetypes-legend-diamond-last-patch',
    { ok: true },
    now - 5_000,
  );
  assert.equal(await svc.oldestCacheAgeMs(), 5_000);
  // 陈旧的无关键 / 废弃切片文件不得把启动延迟打成 0
  await svc.writeCache('bg-hero-stats-mmr-100-past-seven', { ok: true }, now - 86_400_000);
  await svc.writeCache('unrelated-legacy', { ok: true }, now - 86_400_000);
  assert.equal(await svc.oldestCacheAgeMs(), 5_000);
  // 只读文件头拿 fetchedAt：正文非 wrapCache 顺序（fetchedAt 不在最前）时退回整份解析
  fs.writeFileSync(
    path.join(dir, 'arena-discover-latest.json'),
    JSON.stringify({ data: { ok: true }, fetchedAt: now - 9_000 }),
  );
  assert.equal(await svc.oldestCacheAgeMs(), 9_000);
});

test('CloudStatsService.readEnvelope：时钟回拨后短期未来 fetchedAt 仍可读', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-skew-'));
  const now = 2_000_000_000_000;
  const svc = new CloudStatsService(dir, { now: () => now, enabled: true });
  const key = 'bg-hero-stats-mmr-100-last-patch';
  assert.equal(await svc.writeCache(key, { ok: true }, now + 60 * 60 * 1000), true);
  assert.deepEqual(await svc.readCache<{ ok: boolean }>(key), { ok: true });
  assert.deepEqual(await svc.readCacheStale<{ ok: boolean }>(key), { ok: true });
  await svc.writeCache('arena-discover-latest', { ok: true }, now + 30 * 24 * 60 * 60 * 1000);
  assert.equal(await svc.readCache('arena-discover-latest'), null);
  assert.equal(await svc.readCacheStale('arena-discover-latest'), null);
});

test('CloudStatsService.writeCache：写失败返回 false 且 persistFailed 可查', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-persist-'));
  const blocker = path.join(dir, 'not-a-dir');
  fs.writeFileSync(blocker, 'x');
  const svc = new CloudStatsService(blocker, { now: () => 1, enabled: true });
  const name = 'bg-hero-stats-mmr-100-last-patch';
  assert.equal(await svc.writeCache(name, { ok: true }), false);
  const status = svc.endpointStatuses()[name];
  assert.ok(status);
  assert.equal(status.persistFailed, true);
  assert.equal(status.kind, 'bgHero');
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

test('CloudStatsService：空/错结构 200 与网络失败保留有效 stale 缓存', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-stale-'));
  const now = 1_700_000_000_000;
  const payload = {
    heroStats: [
      {
        heroCardId: 'BG_STALE',
        averagePosition: 4.25,
        dataPoints: 500,
        placementDistribution: [{ rank: 1, percentage: 10 }],
      },
    ],
  };
  const oldEnvelope = wrapCache(payload, now - CLOUD_CACHE_TTL_MS - 1);
  const cacheFile = path.join(dir, 'bg-hero-stats-mmr-100-last-patch.json');
  fs.writeFileSync(cacheFile, JSON.stringify(oldEnvelope));
  const responses = [
    () => new Response('', { status: 200 }),
    () => new Response('{}', { status: 200 }),
    () => new Response('down', { status: 503 }),
  ];
  let attempt = 0;
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async () => responses[attempt++](),
  });

  for (let i = 0; i < responses.length; i++) {
    const map = await svc.bgHeroStats();
    assert.equal(map?.get('BG_STALE')?.avgPlace, 4.25);
    assert.deepEqual(JSON.parse(fs.readFileSync(cacheFile, 'utf8')), oldEnvelope);
  }
});

test('CloudStatsService：未来 fetchedAt 超过 7 天视为损坏，新鲜与 stale 均拒绝', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-future-'));
  const now = 1_700_000_000_000;
  fs.writeFileSync(
    path.join(dir, 'future.json'),
    JSON.stringify(wrapCache({ validShape: true }, now + 30 * 24 * 60 * 60 * 1000)),
  );
  const svc = new CloudStatsService(dir, { enabled: true, now: () => now });
  assert.equal(await svc.readCache('future'), null);
  assert.equal(await svc.readCacheStale('future'), null);
});

test('CloudStatsService：构筑聚合覆盖率不足保留旧缓存，达到 9/12 才替换', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-coverage-'));
  const now = 1_700_000_000_000;
  const aggregateFile = path.join(dir, 'constructed-cards-agg-legend-diamond-last-patch.json');
  const oldData = { OLD: { wr: 55, wrN: 500, wrReliable: true } };
  const oldEnvelope = wrapCache(oldData, now - CLOUD_CACHE_TTL_MS - 1);
  fs.writeFileSync(aggregateFile, JSON.stringify(oldEnvelope));
  const overview = {
    archetypeStats: Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: `arch-${i + 1}`,
      winrate: 0.5,
      totalGames: 1200 - i,
    })),
  };
  const detail = {
    cardsData: [{ cardId: 'NEW', drawn: 100, drawnThenWin: 60 }],
  };
  // 2..12 只有过期但有效的端点缓存：可用于回落，不能冒充本轮拉取成功。
  for (let id = 2; id <= 12; id++) {
    fs.writeFileSync(
      path.join(dir, `constructed-archetype-legend-diamond-last-patch-${id}.json`),
      JSON.stringify(wrapCache(detail, now - CLOUD_CACHE_TTL_MS - 1)),
    );
  }
  const detailId = (url: string): number =>
    Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);

  const oneOfTwelve = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      return new Response(JSON.stringify(detailId(url) === 1 ? detail : {}), { status: 200 });
    },
  });
  const retained = await oneOfTwelve.getConstructedCardStats();
  assert.deepEqual(retained, oldData);
  assert.deepEqual(JSON.parse(fs.readFileSync(aggregateFile, 'utf8')), oldEnvelope);

  const nineOfTwelve = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) =>
      new Response(JSON.stringify(detailId(url) <= 9 ? detail : {}), { status: 200 }),
  });
  const replaced = await nineOfTwelve.getConstructedCardStats();
  assert.equal(replaced?.NEW?.wr, 60);
  assert.equal(replaced?.NEW?.wrN, 1200);
  assert.equal(replaced?.OLD, undefined);
  const saved = JSON.parse(fs.readFileSync(aggregateFile, 'utf8')) as {
    fetchedAt: number;
    data: { stats: Record<string, unknown>; sourceUpdatedAt?: number };
  };
  assert.equal(
    saved.fetchedAt,
    now - CLOUD_CACHE_TTL_MS - 1,
    '聚合缓存必须继承最旧输入的抓取时间，不能把 stale 明细重新盖章为当前时刻',
  );
  assert.ok('NEW' in saved.data.stats);
});

test('CloudStatsService：当前卡组命中时返回单一原型切片而非跨原型聚合', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-archetype-'));
  const overview = {
    archetypeStats: Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: i === 1 ? 'matched-deck' : `arch-${i + 1}`,
      winrate: 0.5,
      totalGames: 2000 - i,
    })),
  };
  const row = (cardId: string, wr: number) => ({
    cardId,
    drawn: 1000,
    drawnThenWin: wr * 10,
    mulligan: 1000,
    keptInMulligan: 500,
    keptInMulliganThenWin: wr * 5,
  });
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      const id = Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);
      if (id === 2) {
        return new Response(
          JSON.stringify({
            cardsData: [row('A', 80), row('B', 80), row('C', 80), row('D', 80), row('E', 80)],
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({ cardsData: [row(`OTHER_${id}_1`, 20), row(`OTHER_${id}_2`, 20)] }),
        { status: 200 },
      );
    },
  });

  const cards = await svc.getConstructedCardStats(['CORE_A', 'B', 'C', 'D', 'E']);
  assert.equal(cards?.A?.wr, 80);
  assert.equal(cards?.OTHER_1_1, undefined);
  assert.deepEqual(svc.constructedSelection, {
    aggregate: false,
    archetypeId: 2,
    archetypeName: 'matched-deck',
    matchedCards: 5,
  });
});

test('CloudStatsService：过期原型即使命中当前卡组也不得作为单原型建议', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-stale-selected-'));
  const now = 1_700_000_000_000;
  const overview = {
    archetypeStats: Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: i === 0 ? 'stale-match' : `fresh-${i + 1}`,
      winrate: 0.5,
      totalGames: 2000 - i,
    })),
  };
  const row = (cardId: string) => ({ cardId, drawn: 1000, drawnThenWin: 550 });
  fs.writeFileSync(
    path.join(dir, 'constructed-archetype-legend-diamond-last-patch-1.json'),
    JSON.stringify(
      wrapCache({ cardsData: ['A', 'B', 'C', 'D', 'E'].map(row) }, now - CLOUD_CACHE_TTL_MS - 1),
    ),
  );
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      const id = Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);
      if (id === 1) return new Response('{}', { status: 200 });
      return new Response(JSON.stringify({ cardsData: [row(`OTHER_${id}`)] }), { status: 200 });
    },
  });
  const cards = await svc.getConstructedCardStats(['A', 'B', 'C', 'D', 'E']);
  assert.ok(cards?.A);
  assert.deepEqual(svc.constructedSelection, { aggregate: true });
  assert.equal(svc.constructedUpdatedAt, now - CLOUD_CACHE_TTL_MS - 1);
});

test('CloudStatsService：有卡组但未命中单一原型时仍用热门明细写聚合缓存', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-agg-hot-'));
  const now = 1_700_000_000_000;
  const overview = {
    archetypeStats: Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: `arch-${i + 1}`,
      winrate: 0.5,
      totalGames: 2000 - i,
    })),
  };
  const row = (cardId: string) => ({ cardId, drawn: 1000, drawnThenWin: 550 });
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      return new Response(JSON.stringify({ cardsData: [row('HOT'), row('RARE_CLASS')] }), {
        status: 200,
      });
    },
  });
  const cards = await svc.getConstructedCardStats(['NO_MATCH_A', 'NO_MATCH_B']);
  assert.ok(cards?.HOT);
  assert.deepEqual(svc.constructedSelection, { aggregate: true });
  const aggFile = path.join(dir, 'constructed-cards-agg-legend-diamond-last-patch.json');
  assert.ok(fs.existsSync(aggFile), '有卡组时也要用热门 12 写聚合缓存');
});

test('CloudStatsService：构筑更新时间不被其它数据集缓存命中覆盖', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-constructed-time-'));
  const now = 1_700_000_000_000;
  const constructedAt = now - 2_000;
  const otherAt = now - 1_000;
  fs.writeFileSync(
    path.join(dir, 'constructed-cards-agg-legend-diamond-last-patch.json'),
    JSON.stringify(wrapCache({ CARD: { wr: 55, wrN: 500, wrReliable: true } }, constructedAt)),
  );
  fs.writeFileSync(path.join(dir, 'other.json'), JSON.stringify(wrapCache({ ok: true }, otherAt)));
  const svc = new CloudStatsService(dir, { enabled: true, now: () => now });
  assert.ok(await svc.getConstructedCardStats());
  assert.equal(svc.constructedUpdatedAt, constructedAt);
  assert.deepEqual(await svc.readCache<{ ok: boolean }>('other'), { ok: true });
  assert.equal(svc.updatedAt, otherAt);
  assert.equal(svc.constructedUpdatedAt, constructedAt);
});

test('parseBgHeroStats / parseArenaCardStats: 空/损坏输入返回空 Map', () => {
  assert.equal(parseBgHeroStats(null).size, 0);
  assert.equal(parseBgHeroStats({}).size, 0);
  assert.equal(parseArenaCardStats(null).size, 0);
  assert.equal(parseArenaCardStats({ stats: 'nope' }).size, 0);
  assert.equal(parseConstructedArchetypes(null).size, 0);
  assert.deepEqual(parseConstructedCardStats([]), {});
});

const arenaLookupDb: Record<
  string,
  { name?: string; cost?: number; cardClass?: string; classes?: string[] }
> = {
  MAGE_HI: { name: '火球术', cost: 4, cardClass: 'MAGE' },
  NEU_MID: { name: '黑铁矮人', cost: 4, cardClass: 'NEUTRAL' },
  WAR_TOP: { name: '斩杀', cost: 1, cardClass: 'WARRIOR' },
  MULTI_HP: {
    name: '多职业卡',
    cost: 2,
    cardClass: 'NEUTRAL',
    classes: ['HUNTER', 'PALADIN'],
  },
};

test('topArenaCardsForClass: 职业+中立过滤', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['MAGE_HI', { deckWr: 60, deckN: 100, offeredN: 200 }],
    ['NEU_MID', { drawnWr: 55, drawnN: 100, offeredN: 200 }],
    ['WAR_TOP', { deckWr: 90, deckN: 100, offeredN: 200 }],
    ['ONLY_PR', { pickRate: 80, offeredN: 100 }],
  ]);
  const rows = topArenaCardsForClass(stats, (id) => arenaLookupDb[id], 'MAGE');
  assert.deepEqual(
    rows.map((r) => r.cardId),
    ['MAGE_HI', 'NEU_MID'],
  );
  assert.equal(rows[0].klass, 'MAGE');
  assert.equal(rows[1].klass, 'NEUTRAL');
});

test('topArenaCardsForClass: 多职业卡只进入 classes 明列职业', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['MULTI_HP', { deckWr: 60, deckN: 100, offeredN: 200 }],
  ]);
  assert.deepEqual(
    topArenaCardsForClass(stats, (id) => arenaLookupDb[id], 'HUNTER').map((row) => row.cardId),
    ['MULTI_HP'],
  );
  assert.deepEqual(
    topArenaCardsForClass(stats, (id) => arenaLookupDb[id], 'DRUID').map((row) => row.cardId),
    [],
  );
});

test('topArenaCardsForClass: wr 按 deckWr ?? drawnWr 降序', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['A', { drawnWr: 80, drawnN: 100, offeredN: 100 }],
    ['B', { deckWr: 70, deckN: 100, drawnWr: 99, drawnN: 100, offeredN: 100 }],
    ['C', { deckWr: 85, deckN: 100, offeredN: 100 }],
    ['D', { deckWr: 50, deckN: 100, offeredN: 100 }],
  ]);
  const rows = topArenaCardsForClass(
    stats,
    () => ({ name: 'x', cost: 1, cardClass: 'MAGE' }),
    undefined,
    3,
  );
  assert.deepEqual(
    rows.map((r) => r.cardId),
    ['C', 'A', 'B'],
  );
  assert.equal(rows[0].wr, 85);
  assert.equal(rows[1].wr, 80);
  assert.equal(rows[2].wr, 70);
  assert.equal(rows[0].wrKind, 'deck');
  assert.equal(rows[1].wrKind, 'drawn');
  assert.equal(rows[2].wrKind, 'deck');
  assert.equal(rows[0].n, 100);
  assert.equal(rows[0].offeredN, 100);
  assert.ok(rows[0].wrLowerBound < rows[0].wr);
});

test('topArenaCardsForClass: n=1 的 100% 不压过 n=500 的 60%', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['TINY_100', { deckWr: 100, deckN: 1, offeredN: 10 }],
    ['STABLE_60', { deckWr: 60, deckN: 500, offeredN: 1000 }],
  ]);
  const rows = topArenaCardsForClass(
    stats,
    () => ({ name: 'x', cost: 1, cardClass: 'MAGE', type: 'SPELL' }),
    'MAGE',
  );
  assert.deepEqual(
    rows.map((r) => r.cardId),
    ['STABLE_60'],
  );
  assert.equal(rows[0].n, 500);
  assert.ok(rows[0].n >= ARENA_MIN_WR_SAMPLE);
});

test('topArenaCardsForClass: 无 offered、英雄与极小样本均排除', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['NO_OFFER', { deckWr: 80, deckN: 500 }],
    ['HERO_08', { deckWr: 80, deckN: 500, offeredN: 100 }],
    ['HERO_BY_TYPE', { deckWr: 80, deckN: 500, offeredN: 100 }],
    ['TOO_SMALL', { deckWr: 99, deckN: ARENA_MIN_WR_SAMPLE - 1, offeredN: 100 }],
    ['VALID', { deckWr: 55, deckN: 500, offeredN: 100 }],
  ]);
  const rows = topArenaCardsForClass(
    stats,
    (id) => ({
      name: id,
      cost: 1,
      cardClass: 'MAGE',
      type: id === 'HERO_BY_TYPE' ? 'HERO' : 'SPELL',
    }),
    'MAGE',
  );
  assert.deepEqual(
    rows.map((r) => r.cardId),
    ['VALID'],
  );
});

test('topArenaCardsForClass: klass undefined 不过滤', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['MAGE_HI', { deckWr: 60, deckN: 100, offeredN: 100 }],
    ['NEU_MID', { drawnWr: 55, drawnN: 100, offeredN: 100 }],
    ['WAR_TOP', { deckWr: 90, deckN: 100, offeredN: 100 }],
  ]);
  const rows = topArenaCardsForClass(stats, (id) => arenaLookupDb[id], undefined);
  assert.deepEqual(
    rows.map((r) => r.cardId),
    ['WAR_TOP', 'MAGE_HI', 'NEU_MID'],
  );
});

test('topArenaCardsForClass: 空 Map 返回空数组', () => {
  assert.deepEqual(
    topArenaCardsForClass(new Map(), () => undefined, 'MAGE'),
    [],
  );
});

test('topArenaCardsForClass: 缺 name/cost 兜底为 cardId / 0', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['XYZ', { deckWr: 51, deckN: 100, offeredN: 50, pickRate: 12 }],
  ]);
  const rows = topArenaCardsForClass(stats, () => undefined, undefined);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].cardId, 'XYZ');
  assert.equal(rows[0].name, 'XYZ');
  assert.equal(rows[0].cost, 0);
  assert.equal(rows[0].klass, 'NEUTRAL');
  assert.equal(rows[0].wr, 51);
  assert.equal(rows[0].pickRate, 12);
});

test('CloudStatsService：构筑 overview 与明细走同一天梯切片，overview 只拉一次', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-'));
  const urls: string[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      if (url.includes('overview-from-hourly')) {
        return new Response(
          JSON.stringify({
            lastUpdated: '2026-08-01T12:00:00.000Z',
            archetypeStats: [{ id: 7, name: 'pure-paladin', winrate: 0.5, totalGames: 10 }],
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({
          lastUpdated: '2026-08-01T12:00:00.000Z',
          cardsData: [{ cardId: 'CS2_029', drawn: 100, drawnThenWin: 50 }],
        }),
        { status: 200 },
      );
    },
  });

  const archetypes = await svc.constructedArchetypes();
  assert.ok(archetypes);
  const cards = await svc.getConstructedCardStats();
  assert.ok(cards);
  assert.equal(cards!.CS2_029?.wr, 50);
  assert.equal(svc.constructedSourceUpdatedAt, Date.parse('2026-08-01T12:00:00.000Z'));
  assert.notEqual(svc.constructedUpdatedAt, svc.constructedSourceUpdatedAt);
  const cached = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async () => {
      throw new Error('fresh aggregate cache should avoid network');
    },
  });
  assert.ok(await cached.getConstructedCardStats());
  assert.equal(cached.constructedSourceUpdatedAt, Date.parse('2026-08-01T12:00:00.000Z'));

  const constructed = urls.filter((u) => u.includes('/constructed/stats/archetypes/'));
  assert.ok(constructed.length >= 2);
  for (const u of constructed) {
    assert.match(u, /\/standard\/legend-diamond\/last-patch\//);
  }
  // overview 与 constructedArchetypes 复用同一 URL/缓存键，不应重复拉取
  assert.equal(urls.filter((u) => u.includes('overview-from-hourly')).length, 1);
});

test('CloudStatsService：构筑明细无 lastUpdated 时仍采用 overview 源自报时间', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-no-detail-ts-'));
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        return new Response(
          JSON.stringify({
            lastUpdated: '2026-08-23T05:59:58.000Z',
            archetypeStats: [{ id: 7, name: 'tempo-rogue', winrate: 0.55, totalGames: 200 }],
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({
          cardsData: [{ cardId: 'EX1_012', drawn: 80, drawnThenWin: 44 }],
        }),
        { status: 200 },
      );
    },
  });
  const cards = await svc.getConstructedCardStats();
  assert.ok(cards);
  assert.equal(cards!.EX1_012?.wr, 55);
  assert.equal(svc.constructedSourceUpdatedAt, Date.parse('2026-08-23T05:59:58.000Z'));
  assert.ok(svc.constructedUpdatedAt);
  assert.notEqual(svc.constructedUpdatedAt, svc.constructedSourceUpdatedAt);
});

test('CloudStatsService：并发消费者共享同一 overview 在途请求', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-single-flight-'));
  let overviewRequests = 0;
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        overviewRequests++;
        await new Promise((resolve) => setTimeout(resolve, 20));
        return new Response(
          JSON.stringify({
            archetypeStats: [{ id: 7, name: 'shared', winrate: 0.5, totalGames: 100 }],
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({
          cardsData: [{ cardId: 'CS2_029', drawn: 100, drawnThenWin: 50 }],
        }),
        { status: 200 },
      );
    },
  });
  const [archetypes, cards] = await Promise.all([
    svc.constructedArchetypes(),
    svc.getConstructedCardStats(),
  ]);
  assert.ok(archetypes);
  assert.ok(cards);
  assert.equal(overviewRequests, 1);
});

test('CloudStatsService：fetchFn 同步重入也共享已登记的 overview Promise', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-reentrant-flight-'));
  let overviewRequests = 0;
  let nested: ReturnType<CloudStatsService['constructedArchetypes']> | undefined;
  // 闭包里的 fetchFn 只在 constructedArchetypes() 之后被调用，const 的 TDZ 早已结束；
  // 需要显式类型标注，否则 svc 出现在自身 initializer 里会被推成 any。
  const svc: CloudStatsService = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: (url: string) => {
      if (url.includes('overview-from-hourly')) {
        overviewRequests++;
        if (!nested) nested = svc.constructedArchetypes();
        return Promise.resolve(
          new Response(
            JSON.stringify({
              archetypeStats: [{ id: 7, name: 'reentrant', winrate: 0.5, totalGames: 100 }],
            }),
            { status: 200 },
          ),
        );
      }
      return Promise.resolve(new Response('{}', { status: 200 }));
    },
  });
  const first = await svc.constructedArchetypes();
  assert.ok(first);
  assert.ok(nested);
  assert.ok(await nested);
  assert.equal(overviewRequests, 1);
});

test('CloudStatsService：失败的 single-flight 会清理，下一次可重新请求成功', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-flight-retry-'));
  let attempts = 0;
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: (url: string) => {
      if (!url.includes('overview-from-hourly')) {
        return Promise.resolve(new Response('{}', { status: 200 }));
      }
      attempts++;
      if (attempts === 1) return Promise.reject(new Error('temporary network failure'));
      return Promise.resolve(
        new Response(
          JSON.stringify({
            archetypeStats: [{ id: 8, name: 'retry-success', winrate: 0.52, totalGames: 50 }],
          }),
          { status: 200 },
        ),
      );
    },
  });
  assert.equal(await svc.constructedArchetypes(), null);
  const retried = await svc.constructedArchetypes();
  assert.ok(retried?.has('retry-success'));
  assert.equal(attempts, 2);
});

test('CloudStatsService：configureSlice 后 URL 与缓存键随切片变化', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-slice-'));
  const urls: string[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      return new Response(JSON.stringify({ heroStats: [] }), { status: 200 });
    },
  });
  svc.configureSlice({
    constructedRank: 'legend',
    constructedTime: 'past-seven',
    bgTimeSlice: 'past-three',
  });
  await svc.constructedArchetypes();
  await svc.bgHeroStats();
  assert.ok(urls.some((u) => u.includes('/standard/legend/past-seven/')));
  assert.ok(urls.some((u) => u.includes('/bgs/hero-stats/mmr-100/past-three/')));
  assert.equal(svc.currentSlice().constructedRank, 'legend');
  urls.length = 0;
  svc.configureSlice({ constructedFormat: 'wild' });
  await svc.constructedArchetypes();
  assert.ok(urls.some((u) => u.includes('/wild/legend/past-seven/')));
});

test('pickConstructedSliceRows：对阵+先后手优先，缺失回退顶层', () => {
  const top = [{ cardId: 'A', drawn: 100, drawnThenWin: 50 }];
  const play = [{ cardId: 'A', drawn: 100, drawnThenWin: 80 }];
  const coin = [{ cardId: 'A', drawn: 100, drawnThenWin: 20 }];
  const mage = [{ cardId: 'A', drawn: 100, drawnThenWin: 70 }];
  const mageCoin = [{ cardId: 'A', drawn: 100, drawnThenWin: 10 }];
  const detail = {
    cardsData: top,
    coinPlayInfo: [
      { coinPlay: 'play', cardsData: play },
      { coinPlay: 'coin', cardsData: coin },
    ],
    matchupInfo: [
      {
        opponentClass: 'mage',
        cardsData: mage,
        coinPlayInfo: [{ coinPlay: 'coin', cardsData: mageCoin }],
      },
    ],
  };
  assert.equal(pickConstructedSliceRows(detail).rows, top);
  assert.deepEqual(pickConstructedSliceRows(detail, { coinPlay: 'play' }).applied, {
    coinPlay: 'play',
  });
  assert.equal(pickConstructedSliceRows(detail, { coinPlay: 'play' }).rows[0]?.drawnThenWin, 80);
  assert.equal(pickConstructedSliceRows(detail, { coinPlay: 'coin' }).rows[0]?.drawnThenWin, 20);
  assert.equal(
    pickConstructedSliceRows(detail, { opponentClass: 'MAGE' }).rows[0]?.drawnThenWin,
    70,
  );
  assert.equal(
    pickConstructedSliceRows(detail, { opponentClass: 'DEATHKNIGHT', coinPlay: 'coin' }).rows[0]
      ?.drawnThenWin,
    20,
  );
  assert.deepEqual(
    pickConstructedSliceRows(detail, { opponentClass: 'DEATHKNIGHT', coinPlay: 'coin' }).applied,
    { coinPlay: 'coin' },
  );
  assert.equal(
    pickConstructedSliceRows(detail, { opponentClass: 'deathknight' }).rows[0]?.drawnThenWin,
    50,
  );
  const vsMageCoin = pickConstructedSliceRows(detail, {
    opponentClass: 'MAGE',
    coinPlay: 'coin',
  });
  assert.equal(vsMageCoin.rows[0]?.drawnThenWin, 10);
  assert.deepEqual(vsMageCoin.applied, { opponentClass: 'mage', coinPlay: 'coin' });
});

test('pickConstructedSliceRows：空嵌套 cardsData 回退，不把空切片当结论', () => {
  const top = [{ cardId: 'A', drawn: 100, drawnThenWin: 50 }];
  const detail = {
    cardsData: top,
    coinPlayInfo: [{ coinPlay: 'play', cardsData: [] }],
    matchupInfo: [{ opponentClass: 'mage', cardsData: [] }],
  };
  assert.equal(pickConstructedSliceRows(detail, { coinPlay: 'play' }).rows[0]?.drawnThenWin, 50);
  assert.deepEqual(pickConstructedSliceRows(detail, { coinPlay: 'play' }).applied, {});
  assert.equal(
    pickConstructedSliceRows(detail, { opponentClass: 'mage' }).rows[0]?.drawnThenWin,
    50,
  );
});

test('CloudStatsService：命中单一原型后按明细内 coinPlay/matchup 切片，不另拉 URL', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-mull-slice-'));
  const overview = {
    archetypeStats: Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: i === 1 ? 'matched-deck' : `arch-${i + 1}`,
      winrate: 0.5,
      totalGames: 2000 - i,
    })),
  };
  const row = (cardId: string, wr: number) => ({
    cardId,
    drawn: 1000,
    drawnThenWin: wr * 10,
    drawnBeforeMulligan: 1000,
    keptInMulligan: 500,
    keptInMulliganThenWin: wr * 5,
  });
  const urls: string[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      const id = Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);
      if (id === 2) {
        return new Response(
          JSON.stringify({
            cardsData: [row('A', 50), row('B', 50), row('C', 50), row('D', 50), row('E', 50)],
            coinPlayInfo: [
              {
                coinPlay: 'play',
                cardsData: [row('A', 80), row('B', 80), row('C', 80), row('D', 80), row('E', 80)],
              },
              {
                coinPlay: 'coin',
                cardsData: [row('A', 20), row('B', 20), row('C', 20), row('D', 20), row('E', 20)],
              },
            ],
            matchupInfo: [
              {
                opponentClass: 'mage',
                cardsData: [row('A', 70), row('B', 70), row('C', 70), row('D', 70), row('E', 70)],
                coinPlayInfo: [
                  {
                    coinPlay: 'coin',
                    cardsData: [
                      row('A', 10),
                      row('B', 10),
                      row('C', 10),
                      row('D', 10),
                      row('E', 10),
                    ],
                  },
                ],
              },
            ],
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({ cardsData: [row(`OTHER_${id}_1`, 20), row(`OTHER_${id}_2`, 20)] }),
        { status: 200 },
      );
    },
  });

  const preferred = ['CORE_A', 'B', 'C', 'D', 'E'];
  const unsliced = await svc.getConstructedCardStats(preferred);
  assert.equal(unsliced?.A?.wr, 50);
  assert.deepEqual(svc.constructedSelection, {
    aggregate: false,
    archetypeId: 2,
    archetypeName: 'matched-deck',
    matchedCards: 5,
  });

  const goingFirst = await svc.getConstructedCardStats(preferred, undefined, { coinPlay: 'play' });
  assert.equal(goingFirst?.A?.wr, 80);
  assert.equal(
    svc.constructedSelection && !svc.constructedSelection.aggregate
      ? svc.constructedSelection.coinPlay
      : undefined,
    'play',
  );

  const vsMageCoin = await svc.getConstructedCardStats(preferred, undefined, {
    coinPlay: 'coin',
    opponentClass: 'MAGE',
  });
  assert.equal(vsMageCoin?.A?.wr, 10);
  assert.deepEqual(svc.constructedSelection, {
    aggregate: false,
    archetypeId: 2,
    archetypeName: 'matched-deck',
    matchedCards: 5,
    coinPlay: 'coin',
    opponentClass: 'mage',
  });

  const missingClass = await svc.getConstructedCardStats(preferred, undefined, {
    opponentClass: 'WARRIOR',
  });
  assert.equal(missingClass?.A?.wr, 50);
  assert.equal(
    svc.constructedSelection && !svc.constructedSelection.aggregate
      ? svc.constructedSelection.opponentClass
      : 'missing',
    undefined,
  );

  const detailUrls = urls.filter((u) => u.includes('/archetype/'));
  assert.ok(detailUrls.every((u) => /\/archetype\/\d+\.gz\.json$/.test(u)));
  assert.equal(
    detailUrls.some((u) => /coin|matchup|play/.test(u)),
    false,
  );
});

test('constructedMulliganSliceFrom：只收 coin/play 与非空职业', () => {
  assert.deepEqual(constructedMulliganSliceFrom(), {});
  assert.deepEqual(constructedMulliganSliceFrom('maybe', ''), {});
  assert.deepEqual(constructedMulliganSliceFrom('play', 'MAGE'), {
    coinPlay: 'play',
    opponentClass: 'MAGE',
  });
  assert.deepEqual(constructedMulliganSliceFrom('coin', null), { coinPlay: 'coin' });
});

test('constructedDeckCardIds / buildConstructedRefreshKey：只计 initial>0，切片变化则键变化', () => {
  assert.deepEqual(constructedDeckCardIds(null), []);
  assert.deepEqual(constructedDeckCardIds(undefined), []);
  assert.deepEqual(
    constructedDeckCardIds([
      { initial: 2, cardId: 'B' },
      { initial: 0, cardId: 'SKIP' },
      { initial: 1, cardId: 'A' },
    ]),
    ['A', 'B'],
  );
  const ids = ['A', 'B'];
  const base = buildConstructedRefreshKey(ids);
  assert.notEqual(buildConstructedRefreshKey(ids, { coinPlay: 'play' }), base);
  assert.notEqual(buildConstructedRefreshKey(ids, { opponentClass: 'MAGE' }), base);
  assert.equal(
    buildConstructedRefreshKey(ids, { coinPlay: 'coin', opponentClass: 'mage' }),
    buildConstructedRefreshKey(ids, { coinPlay: 'coin', opponentClass: 'mage' }),
  );
  assert.notEqual(buildConstructedRefreshKey(ids, {}, 'wild'), base);
  assert.equal(buildConstructedRefreshKey(ids, {}, 'standard'), base);
  assert.notEqual(buildConstructedRefreshKey(ids, {}, 'standard', 'PRIEST'), base);
  const sliced = buildConstructedRefreshKey(ids, { coinPlay: 'play' }, 'standard', 'MAGE');
  const unsliced = buildConstructedRefreshKey(ids, {}, 'standard', 'MAGE');
  assert.equal(
    constructedRefreshIdentityKey(sliced),
    constructedRefreshIdentityKey(unsliced),
    '切片段不得进入作废比较',
  );
  assert.notEqual(
    constructedRefreshIdentityKey(buildConstructedRefreshKey(['X'], {}, 'standard', 'MAGE')),
    constructedRefreshIdentityKey(unsliced),
  );
  assert.notEqual(
    constructedRefreshIdentityKey(buildConstructedRefreshKey(ids, {}, 'wild', 'MAGE')),
    constructedRefreshIdentityKey(unsliced),
  );
});

test('selectConstructedArchetypesToLoad：热门 12 之外再补本职业原型', () => {
  const list = [
    ...Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      name: `hot-${i + 1}`,
      totalGames: 2000 - i,
      heroCardClass: 'warlock',
    })),
    { id: 100, name: 'quest-priest', totalGames: 80, heroCardClass: 'priest' },
    { id: 101, name: 'control-priest', totalGames: 60, heroCardClass: 'PRIEST' },
    { id: 102, name: 'tiny-priest', totalGames: 10, heroCardClass: 'priest' },
  ];
  const none = selectConstructedArchetypesToLoad(list);
  assert.equal(none.hot.length, 12);
  assert.equal(none.all.length, 12);
  const priest = selectConstructedArchetypesToLoad(list, 'PRIEST');
  assert.equal(priest.hot.length, 12);
  assert.deepEqual(
    priest.all.slice(12).map((a) => a.id),
    [100, 101, 102],
  );
});

test('getConstructedCardStats：本职业原型不在热门 12 时仍能带上该职业卡的留牌率', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-class-extra-'));
  const overview = {
    archetypeStats: [
      ...Array.from({ length: 12 }, (_, i) => ({
        id: i + 1,
        name: `warlock-${i + 1}`,
        winrate: 0.5,
        totalGames: 2000 - i,
        heroCardClass: 'warlock',
      })),
      { id: 100, name: 'quest-priest', winrate: 0.52, totalGames: 80, heroCardClass: 'priest' },
    ],
  };
  const row = (cardId: string) => ({
    cardId,
    drawn: 1000,
    drawnThenWin: 500,
    drawnBeforeMulligan: 400,
    keptInMulligan: 240,
  });
  const urls: string[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      if (url.includes('overview-from-hourly')) {
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      const id = Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);
      if (id === 100) {
        return new Response(JSON.stringify({ cardsData: [row('SW_433'), row('SW_441')] }), {
          status: 200,
        });
      }
      return new Response(JSON.stringify({ cardsData: [row(`LOCK_${id}`)] }), { status: 200 });
    },
  });
  const withoutClass = await svc.getConstructedCardStats(['SW_433', 'SW_441']);
  assert.equal(withoutClass?.SW_433, undefined);
  urls.length = 0;
  const withClass = await svc.getConstructedCardStats(
    ['SW_433', 'SW_441'],
    undefined,
    undefined,
    'PRIEST',
  );
  assert.ok(urls.some((u) => u.includes('/archetype/100.gz.json')));
  assert.ok(withClass?.SW_433?.mullKeep != null);
  assert.ok(withClass?.SW_441?.mullKeep != null);
});

test('constructedCloudFormat：只在构筑对局跟对局走，非构筑模式保持 standard', () => {
  assert.equal(constructedCloudFormat(), 'standard');
  assert.equal(constructedCloudFormat(false, 'GT_RANKED', 'FT_WILD'), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_RANKED', 'FT_STANDARD'), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_RANKED', 'FT_WILD'), 'wild');
  assert.equal(constructedCloudFormat(true, 'GT_CASUAL', 'FT_WILD'), 'wild');
  assert.equal(constructedCloudFormat(true, 'GT_ARENA', 'FT_WILD'), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_BATTLEGROUNDS', 'FT_WILD'), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_TAVERNBRAWL', 'FT_WILD'), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_RANKED', undefined), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_RANKED', null), 'standard');
  assert.equal(constructedCloudFormat(true, 'GT_RANKED', 'FT_TWIST'), 'standard');
});

test('constructedCacheSliceKey：标准沿用旧键，狂野加前缀', () => {
  assert.equal(
    constructedCacheSliceKey('standard', 'legend-diamond', 'last-patch'),
    'legend-diamond-last-patch',
  );
  assert.equal(
    constructedCacheSliceKey('wild', 'legend-diamond', 'last-patch'),
    'wild-legend-diamond-last-patch',
  );
});

test('mergeConstructedSliceFallback：切片缺留牌率时从原型顶层补回', () => {
  const sliced = {
    A: { wr: 80, wrN: 100, wrReliable: true },
  };
  const unsliced = {
    A: {
      wr: 50,
      wrN: 200,
      wrReliable: true,
      mullKeep: 61,
      mullKeepN: 80,
      mullKeepReliable: true,
    },
    B: { mullKeep: 44, mullKeepN: 40, mullKeepReliable: true },
  };
  const merged = mergeConstructedSliceFallback(sliced, unsliced);
  assert.equal(merged.A?.wr, 80);
  assert.equal(merged.A?.mullKeep, 61);
  assert.equal(merged.A?.mullKeepN, 80);
  assert.equal(merged.A?.mullKeepSliced, false, '补回的留牌率不得标成切片可信');
  assert.equal(merged.B?.mullKeep, 44);
  assert.equal(merged.B?.mullKeepSliced, false);
});

test('mergeBgHeroCloudStats：按 heroCardId 贴场均/前四；无云数据保留原数组', () => {
  const heroes = [{ heroCardId: 'TB_BaconShop_HERO_01', name: 'A' }];
  assert.equal(mergeBgHeroCloudStats(heroes, null), heroes);
  assert.equal(mergeBgHeroCloudStats(heroes, new Map()), heroes);
  const cloud = new Map([['TB_BaconShop_HERO_01', { avgPlace: 3.2, top4: 55, top1: 10, n: 100 }]]);
  const merged = mergeBgHeroCloudStats(heroes, cloud);
  assert.equal(merged[0].avgPlace, 3.2);
  assert.equal(merged[0].top4Pct, 55);
  assert.equal(merged[0].cloudN, 100);
  assert.equal(merged[0].top1Pct, 10);
  const noDist = mergeBgHeroCloudStats(
    heroes,
    new Map([['TB_BaconShop_HERO_01', { avgPlace: 4, n: 3 }]]),
  );
  assert.equal(noDist[0].avgPlace, 4);
  assert.equal(noDist[0].top4Pct, undefined);
  assert.equal(noDist[0].top1Pct, undefined);
  assert.equal('top4Pct' in noDist[0], false);
  assert.equal('avgPlace' in heroes[0], false);
  const bg = { heroes, extra: 1 };
  assert.equal(withMergedBgHeroCloud(bg, heroes), bg);
  const patched = withMergedBgHeroCloud(bg, merged);
  assert.equal(patched.extra, 1);
  assert.equal(patched.heroes, merged);
});

test('cloudFetchHasAny / cloudFetchIncomplete：全失败重试；缺任一片也重试', () => {
  const empty = { bg: 0, arena: 0, arenaUg: 0, archetypes: 0, constructed: false };
  assert.equal(cloudFetchHasAny(empty), false);
  assert.equal(cloudFetchIncomplete(empty), true);
  const full = { bg: 1, arena: 1, arenaUg: 1, archetypes: 1, constructed: true };
  assert.equal(cloudFetchHasAny(full), true);
  assert.equal(cloudFetchIncomplete(full), false);
  assert.equal(cloudFetchHasAny({ ...empty, constructed: true }), true);
  assert.equal(cloudFetchIncomplete({ ...full, arenaUg: 0 }), true);
  assert.equal(CLOUD_STATS_RETRY_MS, 60_000);
  const filled = new Map([['h', 1]]);
  assert.equal(cloudMapIfNonEmpty(filled), filled);
  assert.equal(cloudMapIfNonEmpty(new Map()), undefined);
  assert.equal(cloudMapSize(filled), 1);
  assert.equal(cloudMapSize(new Map()), 0);
  assert.equal(cloudMapSize(undefined), 0);
  assert.equal(cloudStatsShouldEnable(true), true);
  assert.equal(cloudStatsShouldEnable(false), false);
});

test('cloudArchetypesRecord / cloudConstructedView：聚合不下发原型切片', () => {
  assert.deepEqual(cloudArchetypesRecord(new Map([['Secret Mage', { wr: 54.2, n: 900 }]])), {
    'Secret Mage': { wr: 54.2, n: 900 },
  });
  assert.deepEqual(
    cloudConstructedView({ format: 'standard', rank: 'legend', time: 'last-patch' }),
    {
      source: 'Firestone',
      format: 'standard',
      rank: 'legend',
      time: 'last-patch',
      aggregate: true,
    },
  );
  assert.deepEqual(
    cloudConstructedView({
      format: 'standard',
      rank: 'legend',
      time: 'last-patch',
      updatedAt: 10,
      fetchedAt: 20,
      selection: {
        aggregate: false,
        archetypeId: 1,
        archetypeName: 'Secret Mage',
        matchedCards: 8,
        coinPlay: 'play',
        opponentClass: 'mage',
      },
    }),
    {
      source: 'Firestone',
      format: 'standard',
      rank: 'legend',
      time: 'last-patch',
      aggregate: false,
      updatedAt: 10,
      fetchedAt: 20,
      archetypeId: 1,
      archetypeName: 'Secret Mage',
      matchedCards: 8,
      coinPlay: 'play',
      opponentClass: 'mage',
    },
  );
});

test('cloudStateShouldAttach / CLOUD_DECK_REFRESH_MS：关统计或空数据不下发', () => {
  assert.equal(CLOUD_DECK_REFRESH_MS, 500);
  assert.equal(cloudStateShouldAttach(true, 1, false), true);
  assert.equal(cloudStateShouldAttach(true, 0, true), true);
  assert.equal(cloudStateShouldAttach(true, 0, false), false);
  assert.equal(cloudStateShouldAttach(false, 8, true), false);
  assert.equal(cloudConstructedSliceShouldAttach(true), true);
  assert.equal(cloudConstructedSliceShouldAttach(false), false);
  assert.deepEqual(
    cloudSliceFromSettings({
      constructedRank: 'legend',
      constructedTime: 'last-patch',
      bgMmrSlice: 'mmr-100',
      bgTimeSlice: 'past-seven',
    }),
    {
      constructedRank: 'legend',
      constructedTime: 'last-patch',
      bgMmrSlice: 'mmr-100',
      bgTimeSlice: 'past-seven',
      // 设置层未暴露竞技场时间窗时按上游默认 last-patch 兜底
      arenaTimeSlice: 'last-patch',
    },
  );
  assert.equal(
    cloudSliceFromSettings({
      constructedRank: 'legend',
      constructedTime: 'last-patch',
      bgMmrSlice: 'mmr-100',
      bgTimeSlice: 'past-seven',
      arenaTimeSlice: 'current-season',
    }).arenaTimeSlice,
    'current-season',
    '设置层接线后应透传竞技场时间窗',
  );
});

test('resolveArenaCloudSlice：last-patch + 新补丁改 past-3；显式切片不动', async () => {
  const base = {
    constructedRank: 'legend-diamond' as const,
    constructedTime: 'last-patch' as const,
    bgMmrSlice: 'mmr-100' as const,
    bgTimeSlice: 'last-patch' as const,
    arenaTimeSlice: 'last-patch' as const,
  };
  const fresh = await resolveArenaCloudSlice(base, async () => ({
    date: new Date(Date.now() - 12 * 60 * 60 * 1000).toISOString(),
  }));
  assert.equal(fresh.arenaTimeSlice, 'past-3');
  const old = await resolveArenaCloudSlice(base, async () => ({
    date: new Date(Date.now() - 10 * 24 * 60 * 60 * 1000).toISOString(),
  }));
  assert.equal(old.arenaTimeSlice, 'last-patch');
  const explicit = await resolveArenaCloudSlice(
    { ...base, arenaTimeSlice: 'current-season' },
    async () => ({ date: new Date().toISOString() }),
  );
  assert.equal(explicit.arenaTimeSlice, 'current-season');
  const failed = await resolveArenaCloudSlice(base, async () => {
    throw new Error('network');
  });
  assert.equal(failed.arenaTimeSlice, 'last-patch');
});

/* ---------- 端点配置集中 + 用户覆盖（P2-20b） ---------- */

const VALID_HERO_PAYLOAD = {
  heroStats: [
    {
      heroCardId: 'BG_OK',
      averagePosition: 3.9,
      dataPoints: 120,
      placementDistribution: [{ rank: 1, percentage: 11 }],
    },
  ],
};

test('firestoneUrlToCloudPath：本机解包 URL 转相对路径并带上 ?v=', () => {
  const cards = firestoneUrlToCloudPath(
    'https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%/%timePeriod%/%context%.gz.json?v=6',
  );
  assert.deepEqual(cards, {
    base: 'https://static.zerotoheroes.com/api',
    path: 'arena/stats/cards/{mode}/{time}/{context}.gz.json?v=6',
  });
  const bg = firestoneUrlToCloudPath(
    'https://static.zerotoheroes.com/api/bgs/hero-stats/%mmr-folder%/%timeSuffix%/%anomaly%overview-from-hourly.gz.json',
  );
  assert.equal(bg?.path, 'bgs/hero-stats/{mmr}/{time}/overview-from-hourly.gz.json');
  assert.equal(firestoneUrlToCloudPath('https://evil.example/api/x'), undefined);
  const fromPack = cloudEndpointsFromFirestonePack({
    version: '18.13.9',
    extractedAt: 1,
    related: { FOO_1: ['FOO_1t'] },
    groups: {},
    endpoints: {
      arenaCards:
        'https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%/%timePeriod%/%context%.gz.json?v=6',
      discoveryPool: 'https://static.zerotoheroes.com/api/arena/stats/discover/latest.gz.json',
    },
  });
  assert.equal(
    fromPack.config.arenaCardsPath,
    'arena/stats/cards/{mode}/{time}/{context}.gz.json?v=6',
  );
  assert.equal(fromPack.config.arenaDiscoverPath, 'arena/stats/discover/latest.gz.json');
  const merged = mergeCloudEndpoints(DEFAULT_CLOUD_ENDPOINTS, fromPack.config);
  assert.equal(merged.arenaCardsPath.includes('?v=6'), true);
  assert.equal(merged.constructedOverviewPath, DEFAULT_CLOUD_ENDPOINTS.constructedOverviewPath);
  assert.equal(appendQueryIfBare('https://x/a.gz.json', 'v=4'), 'https://x/a.gz.json?v=4');
  assert.equal(appendQueryIfBare('https://x/a.gz.json?v=4', 'v=4'), 'https://x/a.gz.json?v=4');
});

test('fillEndpointTemplate：占位符填充，未知占位符原样保留', () => {
  assert.equal(
    fillEndpointTemplate('arena/stats/cards/{mode}/{time}/global.gz.json', {
      mode: 'arena',
      time: 'current-season',
    }),
    'arena/stats/cards/arena/current-season/global.gz.json',
  );
  assert.equal(fillEndpointTemplate('a/{nope}/b', {}), 'a/{nope}/b');
});

test('loadCloudEndpointsConfig：缺失/损坏文件回内置；逐字段校验非法回退', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-endpoints-'));
  const file = path.join(dir, 'cloud-endpoints.json');

  // 文件不存在 → 全内置
  const missing = loadCloudEndpointsConfig(file);
  assert.deepEqual(missing.config, { ...DEFAULT_CLOUD_ENDPOINTS });
  assert.deepEqual(missing.overridden, []);
  assert.deepEqual(missing.rejected, []);

  // JSON 损坏 → 全内置
  fs.writeFileSync(file, '{broken');
  assert.deepEqual(loadCloudEndpointsConfig(file).config, { ...DEFAULT_CLOUD_ENDPOINTS });

  // 逐字段：合法覆盖生效，非法字段回退内置并记入 rejected
  fs.writeFileSync(
    file,
    JSON.stringify({
      base: 'https://mirror.example.com/api',
      arenaCardsPath: 'mirror/arena/{mode}/{time}/cards.gz.json',
      arenaDraftPath: 'missing-placeholder/{mode}/draft.gz.json', // 缺 {time}
      bgHeroOverviewPath: '/absolute/{mmr}/{time}.json', // 绝对路径
      constructedOverviewPath: '../traversal/{format}/{rank}/{time}.json', // 路径穿越
      constructedArchetypePath: 42, // 非字符串
    }),
  );
  const mixed = loadCloudEndpointsConfig(file);
  assert.equal(mixed.config.base, 'https://mirror.example.com/api');
  assert.equal(mixed.config.arenaCardsPath, 'mirror/arena/{mode}/{time}/cards.gz.json');
  assert.equal(mixed.config.arenaDraftPath, DEFAULT_CLOUD_ENDPOINTS.arenaDraftPath);
  assert.equal(mixed.config.bgHeroOverviewPath, DEFAULT_CLOUD_ENDPOINTS.bgHeroOverviewPath);
  assert.equal(
    mixed.config.constructedOverviewPath,
    DEFAULT_CLOUD_ENDPOINTS.constructedOverviewPath,
  );
  assert.equal(
    mixed.config.constructedArchetypePath,
    DEFAULT_CLOUD_ENDPOINTS.constructedArchetypePath,
  );
  assert.deepEqual(mixed.overridden.sort(), ['arenaCardsPath', 'base']);
  assert.deepEqual(mixed.rejected.sort(), [
    'arenaDraftPath',
    'bgHeroOverviewPath',
    'constructedArchetypePath',
    'constructedOverviewPath',
  ]);

  // base 只收 https 且不带 query/hash
  fs.writeFileSync(file, JSON.stringify({ base: 'http://insecure.example.com/api' }));
  assert.deepEqual(loadCloudEndpointsConfig(file).rejected, ['base']);
  fs.writeFileSync(file, JSON.stringify({ base: 'https://ok.example.com/api?x=1' }));
  assert.deepEqual(loadCloudEndpointsConfig(file).rejected, ['base']);
});

test('CloudStatsService：注入端点配置后 URL 按覆盖生成', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-custom-endpoint-'));
  const urls: string[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    endpoints: {
      ...DEFAULT_CLOUD_ENDPOINTS,
      base: 'https://mirror.example.com/api/', // 末尾斜杠应被归一
      bgHeroOverviewPath: 'mirror/bgs/{mmr}/{time}/overview.gz.json',
    },
    fetchFn: async (url: string) => {
      urls.push(url);
      return new Response(JSON.stringify(VALID_HERO_PAYLOAD), { status: 200 });
    },
  });
  assert.ok(await svc.bgHeroStats());
  assert.deepEqual(urls, [
    'https://mirror.example.com/api/mirror/bgs/mmr-100/last-patch/overview.gz.json',
  ]);
});

/* ---------- 竞技场时间窗切片（P1-6a）：URL 与缓存键都含切片 ---------- */

test('CloudStatsService：loadArenaMetaPatch 解析 currentArenaMetaPatch', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-patch-'));
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async () =>
      new Response(
        JSON.stringify({
          currentArenaMetaPatch: 7,
          patches: [{ number: 7, date: '2026-08-01T00:00:00Z' }],
        }),
        { status: 200 },
      ),
  });
  const patch = await svc.loadArenaMetaPatch();
  assert.equal(patch?.number, 7);
  assert.equal(patch?.date, '2026-08-01T00:00:00Z');
  const again = await svc.loadArenaMetaPatch();
  assert.equal(again?.number, 7);
});

test('CloudStatsService：竞技场时间窗切片进入 URL 与缓存键', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-arena-slice-'));
  const urls: string[] = [];
  const matchPayload = {
    stats: [
      {
        cardId: 'AR_1',
        stats: { drawn: 100, drawnThenWin: 55, decksWithCard: 50, decksWithCardThenWin: 25 },
      },
    ],
  };
  const draftPayload = {
    stats: [{ cardId: 'AR_1', statsByWins: { '0': { offered: 40, picked: 10 } } }],
  };
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      return new Response(JSON.stringify(url.includes('/draft/') ? draftPayload : matchPayload), {
        status: 200,
      });
    },
  });

  // 默认 last-patch（与 Firestone 默认一致）
  assert.ok(await svc.arenaCardStats('underground'));
  assert.ok(urls.every((u) => u.includes('/arena-underground/last-patch/')));
  assert.equal(
    fs.existsSync(path.join(dir, 'arena-cards-arena-underground-last-patch-global.json')),
    true,
    '缓存键必须含 mode、时间窗切片与 context',
  );

  // 切到 current-season：URL 与缓存键同步变化，last-patch 缓存不被串用
  urls.length = 0;
  svc.configureSlice({ arenaTimeSlice: 'current-season' });
  assert.ok(await svc.arenaCardStats('underground'));
  assert.equal(urls.length, 2, '切片变化后不得命中旧切片缓存');
  assert.ok(urls.every((u) => u.includes('/arena-underground/current-season/')));
  assert.equal(
    fs.existsSync(path.join(dir, 'arena-cards-arena-underground-current-season-global.json')),
    true,
  );
  assert.equal(
    fs.existsSync(path.join(dir, 'arena-draft-arena-underground-current-season-global.json')),
    true,
  );
  assert.equal(svc.currentSlice().arenaTimeSlice, 'current-season');
});

test('CloudStatsService：职业分表走 {context}；非法 context 回退 global', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-arena-class-'));
  const urls: string[] = [];
  const matchPayload = {
    stats: [
      {
        cardId: 'AR_1',
        stats: { drawn: 100, drawnThenWin: 55, decksWithCard: 50, decksWithCardThenWin: 25 },
      },
    ],
  };
  const draftPayload = {
    stats: [{ cardId: 'AR_1', statsByWins: { '0': { offered: 40, picked: 10 } } }],
  };
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      urls.push(url);
      return new Response(JSON.stringify(url.includes('/draft/') ? draftPayload : matchPayload), {
        status: 200,
      });
    },
  });
  assert.equal(arenaEndpointSupportsContext(DEFAULT_CLOUD_ENDPOINTS.arenaCardsPath), true);
  assert.equal(normalizeArenaStatContext('MAGE'), 'mage');
  assert.equal(normalizeArenaStatContext('nope'), 'global');
  assert.ok(await svc.arenaCardStats('underground', 'mage'));
  assert.ok(urls.every((u) => u.includes('/arena-underground/last-patch/mage.gz.json')));
  urls.length = 0;
  assert.ok(await svc.arenaCardStats('underground', '../etc'));
  assert.ok(urls.every((u) => u.includes('/global.gz.json')));
});

test('parseArenaDiscoverPool：cards[].cardId 去重', () => {
  assert.deepEqual(
    parseArenaDiscoverPool({
      cards: [{ cardId: 'CS2_029' }, { cardId: 'CS2_029' }, { cardId: 'EX1_116' }],
    }),
    ['CS2_029', 'EX1_116'],
  );
  assert.deepEqual(parseArenaDiscoverPool({}), []);
  assert.equal(DEFAULT_CLOUD_ENDPOINTS.arenaDiscoverPath.includes('discover/latest'), true);
});

/* ---------- 每端点结构化状态 API（P2-20c） ---------- */

test('CloudStatsService：端点状态记录成功→降级(stale 回落)→恢复全过程', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-status-'));
  let now = 1_700_000_000_000;
  let mode: 'ok' | 'http-fail' | 'ok-again' = 'ok';
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async () => {
      if (mode === 'http-fail') return new Response('down', { status: 503 });
      return new Response(JSON.stringify(VALID_HERO_PAYLOAD), { status: 200 });
    },
  });
  const name = 'bg-hero-stats-mmr-100-last-patch';

  // 1) 网络成功：lastSuccessTs=now，无 lastError，不降级
  assert.ok(await svc.bgHeroStats());
  let status = svc.endpointStatuses()[name];
  assert.ok(status);
  assert.equal(status.kind, 'bgHero');
  assert.equal(status.degraded, false);
  assert.equal(status.lastSuccessTs, now);
  assert.equal(status.lastError, undefined);
  assert.equal(svc.cloudDegraded(), false);

  // 2) TTL 过期后上游 503：stale 回落可用，但端点标记降级并记录结构化原因
  const firstFetchAt = now;
  now += CLOUD_CACHE_TTL_MS + 1;
  mode = 'http-fail';
  assert.ok(await svc.bgHeroStats(), 'stale 回落仍应可用');
  status = svc.endpointStatuses()[name];
  assert.equal(status.degraded, true);
  assert.equal(status.lastSuccessTs, firstFetchAt, 'lastSuccessTs 保持 stale 数据的落盘时间');
  assert.equal(status.lastError?.reason, 'http');
  assert.equal(status.lastError?.detail, 'HTTP 503');
  assert.equal(status.lastError?.ts, now);
  assert.equal(svc.cloudDegraded(), true);

  // 3) 端点恢复：降级清除、lastError 清空、lastSuccessTs 前移
  mode = 'ok-again';
  assert.ok(await svc.bgHeroStats());
  status = svc.endpointStatuses()[name];
  assert.equal(status.degraded, false);
  assert.equal(status.lastSuccessTs, now);
  assert.equal(status.lastError, undefined);
  assert.equal(svc.cloudDegraded(), false);
});

test('CloudStatsService：无缓存时结构非法/网络异常分别记因且无数据', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-status-fail-'));
  let behavior: 'bad-shape' | 'network' = 'bad-shape';
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async () => {
      if (behavior === 'network') throw new Error('ECONNREFUSED');
      return new Response('{}', { status: 200 });
    },
  });
  const name = 'bg-hero-stats-mmr-100-last-patch';

  // 200 但端点校验拒绝 → invalid-payload；无 stale 可回落 → 返回 null
  assert.equal(await svc.bgHeroStats(), null);
  let status = svc.endpointStatuses()[name];
  assert.equal(status.degraded, true);
  assert.equal(status.lastSuccessTs, undefined);
  assert.equal(status.lastError?.reason, 'invalid-payload');

  // 传输层异常 → network，detail 携带原始错误信息
  behavior = 'network';
  assert.equal(await svc.bgHeroStats(), null);
  status = svc.endpointStatuses()[name];
  assert.equal(status.lastError?.reason, 'network');
  assert.match(status.lastError?.detail ?? '', /ECONNREFUSED/);
});

test('CloudStatsService：configureSlice 清空旧切片端点状态；请求携带统一 UA', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-status-slice-'));
  const seenUa: (string | undefined)[] = [];
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (_url: string, init?: RequestInit) => {
      seenUa.push((init?.headers as Record<string, string> | undefined)?.['User-Agent']);
      return new Response(JSON.stringify(VALID_HERO_PAYLOAD), { status: 200 });
    },
  });
  assert.ok(await svc.bgHeroStats());
  assert.equal(Object.keys(svc.endpointStatuses()).length, 1);
  assert.deepEqual(seenUa, ['Mozilla/5.0 HearthMate']);

  svc.configureSlice({ bgTimeSlice: 'past-seven' });
  assert.deepEqual(svc.endpointStatuses(), {}, '切片变化后旧状态不再描述当前配置');
  assert.equal(svc.cloudDegraded(), false);
});

/* ---------- D-04 / D-07 / D-15 / D-23 ---------- */

test('CloudStatsService.updatedAt：只在新鲜路径累进，stale 回落写 staleUpdatedAt（D-04）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-updatedat-'));
  const now = 3_000_000_000_000;
  const svc = new CloudStatsService(dir, { enabled: true, now: () => now });
  await svc.writeCache('newer', { ok: true }, now - 1_000);
  await svc.writeCache('older', { ok: true }, now - 5_000);
  await svc.readCache('newer');
  assert.equal(svc.updatedAt, now - 1_000);
  // 7 端点并发下完成顺序不得决定显示时间：较老的新鲜缓存不能把它拉回去
  await svc.readCache('older');
  assert.equal(svc.updatedAt, now - 1_000, 'updatedAt 只 Math.max 累进');
  assert.equal(svc.staleUpdatedAt, undefined);

  await svc.writeCache('ancient', { ok: true }, now - CLOUD_CACHE_TTL_MS - 10_000);
  assert.deepEqual(await svc.readCacheStale<{ ok: boolean }>('ancient'), { ok: true });
  assert.equal(svc.updatedAt, now - 1_000, 'stale 回落不倒退 updatedAt');
  assert.equal(svc.staleUpdatedAt, now - CLOUD_CACHE_TTL_MS - 10_000);
});

test('CloudStatsService.pruneCache：清理超龄废弃缓存文件（D-07）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-prune-'));
  const now = 3_000_000_000_000;
  const svc = new CloudStatsService(dir, { enabled: true, now: () => now });
  await svc.writeCache('constructed-cards-detail-9999', { ok: true }, now);
  await svc.writeCache('bg-hero-stats-mmr-100-last-patch', { ok: true }, now);
  const stale = path.join(dir, 'constructed-cards-detail-9999.json');
  // mtime 走文件系统墙钟：注入的逻辑 now() 不参与年龄判断
  const old = new Date(Date.now() - CLOUD_CACHE_PRUNE_AGE_MS - 60_000);
  fs.utimesSync(stale, old, old);
  fs.writeFileSync(path.join(dir, 'not-json.txt'), 'x');

  const removed = await svc.pruneCache();
  assert.deepEqual(removed, ['constructed-cards-detail-9999.json']);
  assert.equal(fs.existsSync(stale), false);
  assert.equal(fs.existsSync(path.join(dir, 'bg-hero-stats-mmr-100-last-patch.json')), true);
  assert.equal(fs.existsSync(path.join(dir, 'not-json.txt')), true);
  assert.deepEqual(await new CloudStatsService(path.join(dir, 'nope')).pruneCache(), []);
});

test('端点 validator 只做浅层扫描，与 parse* 口径一致（D-15）', () => {
  // 有效载荷：validator 通过且 parse 出条目
  assert.equal(
    isValidBgHeroPayload({ heroStats: [{ heroCardId: 'A', averagePosition: 4 }] }),
    false,
  );
  assert.equal(
    isValidBgHeroPayload({
      heroStats: [{ heroCardId: 'A', averagePosition: 4, dataPoints: 10 }],
    }),
    true,
  );
  assert.equal(isValidBgHeroPayload({ heroStats: [] }), false);
  assert.equal(isValidBgHeroPayload(null), false);
  assert.equal(
    isValidBgHeroPayload({
      heroStats: [{ heroCardId: 'A', averagePosition: 4, dataPoints: Number.NaN }],
    }),
    false,
    'NaN 样本量不算有效数据',
  );
  assert.equal(
    isValidConstructedOverviewPayload({ archetypeStats: [{ name: 'a', winrate: 0.5 }] }),
    false,
  );
  assert.equal(
    isValidConstructedOverviewPayload({
      archetypeStats: [{ name: 'a', winrate: 0.5, totalGames: 10 }],
    }),
    true,
  );
  assert.equal(
    isValidArenaMatchPayload({ stats: [{ cardId: 'A', stats: { drawn: 10, drawnThenWin: 6 } }] }),
    true,
  );
  assert.equal(
    isValidArenaMatchPayload({ stats: [{ cardId: 'A', stats: { drawn: 0, drawnThenWin: 0 } }] }),
    false,
  );
});

test('getConstructedCardStats：同参数在途复用，旧代际不写实例字段（D-23）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-inflight-'));
  const now = 3_100_000_000_000;
  let overviewHits = 0;
  let release: (() => void) | null = null;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const svc = new CloudStatsService(dir, {
    enabled: true,
    now: () => now,
    fetchFn: async (url: string) => {
      if (url.includes('overview')) {
        overviewHits++;
        await gate;
        return new Response('{}', { status: 200 });
      }
      return new Response('{}', { status: 200 });
    },
  });
  const a = svc.getConstructedCardStats(['CS2_029']);
  const b = svc.getConstructedCardStats(['CS2_029']);
  release!();
  const [ra, rb] = await Promise.all([a, b]);
  assert.equal(ra, rb, '同参数在途调用共用一次拉取');
  assert.equal(overviewHits, 1);
});

test('parseConstructedCardStats: 跨原型聚合按剥前缀后的 id 累加（D-05）', () => {
  // 上游同一端点混写 CORE_X 与 X（archetypes.json 三个 CORE_ 核心卡已实证）
  const cards = parseConstructedCardStats([
    [{ cardId: 'CORE_CS2_029', drawn: 100, drawnThenWin: 60 }],
    [{ cardId: 'CS2_029', drawn: 100, drawnThenWin: 40 }],
    [{ cardId: 'VAN_CS2_029', drawn: 200, drawnThenWin: 100 }],
  ]);
  assert.deepEqual(Object.keys(cards), ['CS2_029'], '别名不再各算一份，样本量不再被切碎');
  assert.equal(cards.CS2_029.wrN, 400);
  assert.equal(cards.CS2_029.wr, 50);
});

/* ---------- D7 邻项：端点分类修正 ---------- */

test('inferEndpointKind：配置端点与聚合件不再错分，认不出的键返回 unknown', () => {
  const svc = new CloudStatsService(fs.mkdtempSync(path.join(os.tmpdir(), 'hm-kind-')), {
    enabled: true,
  });
  const kindOf = (name: string): string =>
    (svc as unknown as { inferEndpointKind(n: string): string }).inferEndpointKind(name);

  assert.equal(kindOf('arena-meta-patch'), 'arenaMetaPatch', 'patches.json 是配置端点，不是卡表');
  assert.equal(
    kindOf('constructed-cards-agg-standard-legend-diamond-last-patch'),
    'constructedOverview',
    '合并聚合件属 overview 级，不是单原型明细',
  );
  assert.equal(
    kindOf('constructed-archetypes-standard-legend-diamond-last-patch'),
    'constructedOverview',
  );
  assert.equal(
    kindOf('constructed-archetype-standard-legend-diamond-last-patch-42'),
    'constructedDetail',
  );
  assert.equal(kindOf('bg-hero-stats-mmr-100-last-patch'), 'bgHero');
  assert.equal(kindOf('arena-draft-arena-last-patch-ctx'), 'arenaDraft');
  assert.equal(kindOf('arena-cards-arena-last-patch-ctx'), 'arenaCards');
  assert.equal(kindOf('arena-classes-arena-last-patch'), 'arenaCards');
  assert.equal(kindOf('arena-discover-latest'), 'arenaCards');
  assert.equal(kindOf('something-new'), 'unknown', '兜底不得再一律算成竞技场卡表');
});
