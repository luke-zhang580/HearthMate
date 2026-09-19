import test from 'node:test';
import assert from 'node:assert/strict';
import {
  BG_LEADERBOARD_MAX_PAGES,
  BG_LEADERBOARD_PAGE_SIZE,
  BG_LEADERBOARD_REGIONS,
  bgLeaderboardUrl,
  fetchBgLeaderboardRegion,
  leaderboardIndex,
  leaderboardNameKey,
  lookupOppMmr,
  matchLeaderboardName,
  mergeBgLeaderboardRows,
  parseBgLeaderboardRows,
} from '../bgLeaderboard';

/**
 * 真实响应形状（2026-09-09 实测 hearthstone.blizzard.com，节选）：
 * accountid 是昵称、不含 `#discriminator`；每页 25 行；无分页元数据。
 * 旧夹具杜撰了 `A#1` 形式的 accountid，把「完整 BattleTag 精确相等」锁成规格（B-03）。
 */
function realPage(rows: { rank: number; accountid: string; rating: number }[]): unknown {
  return {
    seasonId: 19,
    leaderboard: { rows },
    regions: { US: 1, EU: 2, AP: 3 },
    region: 'US',
  };
}

const REAL_ROWS = [
  { rank: 1, accountid: 'hsmt', rating: 17218 },
  { rank: 2, accountid: 'BeterBabbit', rating: 17090 },
  { rank: 3, accountid: 'WobbleWeezy', rating: 15512 },
  { rank: 10, accountid: 'Леший', rating: 13901 },
];

test('parseBgLeaderboardRows：真实响应形状（accountid 无 #）解析；非法丢弃', () => {
  assert.deepEqual(parseBgLeaderboardRows(null), []);
  const rows = parseBgLeaderboardRows(
    realPage([
      ...REAL_ROWS,
      { rank: 5, accountid: '', rating: 1 },
      { rank: 6, accountid: 'Bad', rating: Number('x') },
    ]),
  );
  assert.equal(rows.length, 4);
  assert.deepEqual(rows[0], { name: 'hsmt', rating: 17218, rank: 1 });
  assert.deepEqual(rows[3], { name: 'Леший', rating: 13901, rank: 10 });
});

test('leaderboardNameKey：去 #discriminator、去空白、小写', () => {
  assert.equal(leaderboardNameKey('BeterBabbit#1234'), 'beterbabbit');
  assert.equal(leaderboardNameKey('  hsmt '), 'hsmt');
  assert.equal(leaderboardNameKey('Леший#2'), 'леший');
  assert.equal(leaderboardNameKey('#123'), '');
  assert.equal(leaderboardNameKey(undefined), '');
});

test('matchLeaderboardName / lookupOppMmr：Power.log 完整 BattleTag 按昵称命中榜单', () => {
  const rows = parseBgLeaderboardRows(realPage(REAL_ROWS));
  // Power.log 的 PlayerName 形如 Foo#1234；榜单 accountid 只有 Foo
  assert.equal(matchLeaderboardName(rows, 'BeterBabbit#1234')?.row.rating, 17090);
  assert.equal(matchLeaderboardName(rows, 'beterbabbit#9')?.row.rating, 17090, '大小写与序号无关');
  assert.equal(matchLeaderboardName(rows, 'hsmt')?.row.rank, 1, '无 # 的名字同样命中');
  assert.equal(matchLeaderboardName(rows, 'Леший#77')?.row.rating, 13901);
  assert.equal(matchLeaderboardName(rows, 'Nobody#1'), undefined);
  assert.equal(matchLeaderboardName(rows, ''), undefined);
  const hits = lookupOppMmr(rows, [
    'BeterBabbit#1234',
    'beterbabbit#5',
    'Nope#1',
    undefined,
    'hsmt#2',
  ]);
  assert.deepEqual(
    hits.map((h) => h.name),
    ['BeterBabbit', 'hsmt'],
    '同一昵称不同序号只出一条；未命中不下伪分',
  );
});

test('B9：公开榜只给昵称 → 命中一律标「疑似」；完整 BattleTag 逐字符相同才算精确', () => {
  const rows = parseBgLeaderboardRows(realPage(REAL_ROWS));
  // 实测响应的 accountid 不含 #discriminator：现实中的命中全是 approx
  assert.equal(matchLeaderboardName(rows, 'BeterBabbit#1234')?.kind, 'approx');
  assert.equal(lookupOppMmr(rows, ['BeterBabbit#1234'])[0]?.approx, true);

  // 榜单行若带上 discriminator 且与日志逐字符相同 → 精确
  const tagged = [{ name: 'Foo#1234', rating: 12000, rank: 7 }];
  assert.equal(matchLeaderboardName(tagged, 'Foo#1234')?.kind, 'exact');
  assert.equal(lookupOppMmr(tagged, ['Foo#1234'])[0]?.approx, undefined);
  assert.equal(matchLeaderboardName(tagged, 'Foo#9999')?.kind, 'approx', '序号不同不算精确');
  assert.equal(matchLeaderboardName(tagged, 'Foo')?.kind, 'approx', '日志没有序号也不算精确');

  // 跨区重名：即使某一行带序号也只能算疑似，因为取的是「第一条」
  const dupes = [
    { name: 'Foo#1234', rating: 12000 },
    { name: 'foo', rating: 9000 },
  ];
  const hit = matchLeaderboardName(dupes, 'Foo#1234');
  assert.equal(hit?.dupes, 2);
  assert.equal(hit?.kind, 'approx', '榜内重名时不得宣称精确');
});

test('leaderboardIndex：按 rows 数组身份缓存，不重复 toLowerCase 全表（B-23）', () => {
  const rows = parseBgLeaderboardRows(realPage(REAL_ROWS));
  assert.equal(leaderboardIndex(rows), leaderboardIndex(rows), '同一数组复用索引');
  assert.notEqual(leaderboardIndex(rows), leaderboardIndex(rows.slice()), '新数组重建');
  assert.equal(leaderboardIndex(rows).get('wobbleweezy')?.row.rank, 3);
});

test('mergeBgLeaderboardRows：跨区按昵称去重，先到先得', () => {
  const merged = mergeBgLeaderboardRows([
    [{ name: 'hsmt', rating: 17218, rank: 1 }],
    [
      { name: 'HSMT', rating: 100, rank: 9 },
      { name: 'Other', rating: 200 },
    ],
  ]);
  assert.deepEqual(
    merged.map((r) => `${r.name}:${r.rating}`),
    ['hsmt:17218', 'Other:200'],
  );
});

test('bgLeaderboardUrl / regions：含 CN 区；页码钳到 [1, MAX_PAGES]（B-23）', () => {
  assert.deepEqual([...BG_LEADERBOARD_REGIONS], ['US', 'EU', 'AP', 'CN']);
  assert.ok(bgLeaderboardUrl('CN', 1).includes('region=CN'));
  assert.ok(bgLeaderboardUrl('US', 3).endsWith('page=3'));
  assert.ok(bgLeaderboardUrl('US', 0).endsWith('page=1'));
  assert.ok(bgLeaderboardUrl('US', 999).endsWith(`page=${BG_LEADERBOARD_MAX_PAGES}`));
  assert.ok(BG_LEADERBOARD_MAX_PAGES > 1, '不得只抓第一页');
});

test('fetchBgLeaderboardRegion：顺序翻页，不足一页即停；页失败保留已得；全失败 null', async () => {
  const full = (page: number) =>
    realPage(
      Array.from({ length: BG_LEADERBOARD_PAGE_SIZE }, (_, i) => ({
        rank: (page - 1) * BG_LEADERBOARD_PAGE_SIZE + i + 1,
        accountid: `p${page}_${i}`,
        rating: 10_000 - i,
      })),
    );
  const urls: string[] = [];
  const rows = await fetchBgLeaderboardRegion('EU', async (url) => {
    urls.push(url);
    const page = Number(/page=(\d+)/.exec(url)![1]);
    if (page <= 2) return full(page);
    return realPage([{ rank: 51, accountid: 'tail', rating: 9000 }]);
  });
  assert.equal(urls.length, 3, '第 3 页不足 25 行即停止');
  assert.equal(rows?.length, 51);
  assert.ok(urls.every((u) => u.includes('region=EU')));

  const partial = await fetchBgLeaderboardRegion('AP', async (url) => {
    const page = Number(/page=(\d+)/.exec(url)![1]);
    if (page === 1) return full(1);
    throw new Error('down');
  });
  assert.equal(partial?.length, BG_LEADERBOARD_PAGE_SIZE, '后续页失败时保留第 1 页');

  const none = await fetchBgLeaderboardRegion('US', async () => {
    throw new Error('down');
  });
  assert.equal(none, null, '一页都没拿到 → null（调用方计为该区失败）');

  let calls = 0;
  await fetchBgLeaderboardRegion('CN', async (url) => {
    calls++;
    return full(Number(/page=(\d+)/.exec(url)![1]));
  });
  assert.equal(calls, BG_LEADERBOARD_MAX_PAGES, '永远满页时受 MAX_PAGES 封顶');
});
