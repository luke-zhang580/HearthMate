import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ARENA_SETS_36_0, CardData, CardsDb, STANDARD_SETS } from '../cards';
import {
  CARD_SETS_CACHE_VERSION,
  decodeCardSetsCache,
  deriveSetsFrom,
  officialStandardPageUrl,
  parseOfficialCardsPage,
} from '../cardSets';

function tmp(prefix: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

/** 造 n 张同系列卡；dbfId 连续，便于按 dbfId 回查 */
function cardsOfSet(set: string, from: number, n: number): CardData[] {
  const out: CardData[] = [];
  for (let i = 0; i < n; i++) {
    out.push({
      id: `${set}_${from + i}`,
      dbfId: from + i,
      name: `${set}-${i}`,
      cost: 1,
      type: 'SPELL',
      collectible: true,
      set,
    });
  }
  return out;
}

const DERIVED_STANDARD = ['CATACLYSM', 'CORE', 'EMERALD_DREAM', 'ESCAPEFROM_VIOLET_HOLD'];
const CARDS: CardData[] = DERIVED_STANDARD.flatMap((set, i) =>
  cardsOfSet(set, 1000 + i * 1000, 200),
).concat(cardsOfSet('WILD_WEST', 90_000, 200));

function officialPage(page: number, dbfIds: number[], pageCount: number): Response {
  return new Response(
    JSON.stringify({
      page,
      pageCount,
      cardCount: dbfIds.length,
      cards: dbfIds.map((id) => ({ id, cardSetId: 1, name: 'x' })),
    }),
    { status: 200 },
  );
}

/** 官网 `?set=standard` 桩：按 page 参数切片；其余 URL（build 探测）给空响应 */
function officialFetch(
  dbfIds: number[],
  pageSize = 300,
  onCall?: (url: string) => void,
): typeof fetch {
  const pageCount = Math.max(1, Math.ceil(dbfIds.length / pageSize));
  return (async (input: unknown) => {
    const url = String(input);
    onCall?.(url);
    if (!url.startsWith('https://hearthstone.blizzard.com/'))
      return new Response('', { status: 200 });
    const page = Number(new URL(url).searchParams.get('page') ?? '1');
    return officialPage(page, dbfIds.slice((page - 1) * pageSize, page * pageSize), pageCount);
  }) as unknown as typeof fetch;
}

test('deriveSetsFrom：命中不足 / 系列数离谱一律不采信', () => {
  const setOf = (n: number) => (n < 100 ? `S${n % 4}` : undefined);
  assert.equal(deriveSetsFrom([1, 2, 3], setOf, 10).ok, false);
  const many = Array.from({ length: 50 }, (_, i) => i);
  const ok = deriveSetsFrom(many, setOf, 10);
  assert.equal(ok.ok, true);
  assert.deepEqual(ok.ok && ok.sets, ['S0', 'S1', 'S2', 'S3']);
  // 只有两个系列：低于 CARD_SETS_MIN_DISTINCT
  const narrow = deriveSetsFrom(many, (n) => `S${n % 2}`, 10);
  assert.equal(narrow.ok, false);
});

test('parseOfficialCardsPage：取 dbfId 与页数；结构异常返回 undefined', () => {
  const page = parseOfficialCardsPage({ pageCount: 3, cards: [{ id: 7 }, { id: 8 }] });
  assert.deepEqual(page, { dbfIds: [7, 8], pageCount: 3 });
  assert.equal(parseOfficialCardsPage({ cards: [{ id: 'x' }] }), undefined);
  assert.equal(parseOfficialCardsPage({ nope: 1 }), undefined);
  assert.match(officialStandardPageUrl(2), /set=standard.*page=2/);
});

test('L5 标准卡池：从官网 set=standard 派生，多页合并并写缓存', async () => {
  const dir = tmp('hm-std-derive-');
  const orig = globalThis.fetch;
  const urls: string[] = [];
  const standardDbfIds = CARDS.filter((c) => c.set !== 'WILD_WEST').map((c) => c.dbfId);
  globalThis.fetch = officialFetch(standardDbfIds, 300, (u) => urls.push(u));
  try {
    const db = new CardsDb(dir);
    db.loadFromArray(CARDS);
    assert.equal(db.cardSetsStatus().standard.source, 'builtin');
    assert.deepEqual([...db.standardSets()].sort(), [...STANDARD_SETS].sort());

    assert.equal(await db.refreshStandardSets(), true);
    assert.deepEqual([...db.standardSets()].sort(), DERIVED_STANDARD);
    assert.equal(db.isStandardSet('WILD_WEST'), false, '退环境系列不得混入派生标准池');
    assert.equal(db.isStandardSet('CORE'), true);
    assert.equal(db.isStandardSet(undefined), false);
    const status = db.cardSetsStatus();
    assert.equal(status.standard.source, 'derived');
    assert.equal(status.standard.matched, 800);
    assert.equal(status.standard.failures, 0);
    assert.equal(urls.filter((u) => u.includes('set=standard')).length, 3, '三页应全部取回');

    // 离线重启：缓存直接生效，不再走网络
    globalThis.fetch = (async () => {
      throw new Error('offline');
    }) as typeof fetch;
    const restarted = new CardsDb(dir);
    restarted.loadFromArray(CARDS);
    assert.deepEqual([...restarted.standardSets()].sort(), DERIVED_STANDARD);
    assert.equal(restarted.cardSetsStatus().standard.source, 'cache');
  } finally {
    globalThis.fetch = orig;
  }
});

test('L5 标准卡池：上游改版 / 命中过低时回落内置常量并计 diag', async () => {
  const dir = tmp('hm-std-fallback-');
  const orig = globalThis.fetch;
  try {
    // 结构异常
    globalThis.fetch = (async (input: unknown) =>
      String(input).startsWith('https://hearthstone.blizzard.com/')
        ? new Response(JSON.stringify({ wrong: 'shape' }), { status: 200 })
        : new Response('', { status: 200 })) as unknown as typeof fetch;
    const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    db.loadFromArray(CARDS);
    assert.equal(await db.refreshStandardSets(), false);
    assert.deepEqual([...db.standardSets()].sort(), [...STANDARD_SETS].sort());
    assert.equal(db.cardSetsStatus().standard.source, 'builtin');
    assert.equal(db.cardSetsStatus().standard.failures, 1);

    // 结构合法但命中太少（分页被截断）
    globalThis.fetch = officialFetch([1000, 1001, 2000], 300);
    assert.equal(await db.refreshStandardSets(), false);
    const status = db.cardSetsStatus();
    assert.equal(status.standard.source, 'builtin');
    assert.equal(status.standard.failures, 2);
    assert.match(status.standard.lastError ?? '', /matched 3 </);
    assert.equal(fs.existsSync(path.join(dir, 'card-sets-v1.json')), false, '失败不得写缓存');
  } finally {
    globalThis.fetch = orig;
  }
});

test('L5 竞技场卡池：由已抓取的发现池反推，不额外走网络', () => {
  const dir = tmp('hm-arena-derive-');
  const db = new CardsDb(dir);
  db.loadFromArray(CARDS);
  assert.deepEqual([...db.arenaSets()].sort(), [...ARENA_SETS_36_0].sort());

  const pool = CARDS.filter((c) => c.set !== 'CATACLYSM').map((c) => c.id);
  assert.equal(db.applyArenaDiscoverPool(pool), true);
  assert.deepEqual([...db.arenaSets()].sort(), [
    'CORE',
    'EMERALD_DREAM',
    'ESCAPEFROM_VIOLET_HOLD',
    'WILD_WEST',
  ]);
  assert.equal(db.isArenaSet('CATACLYSM'), false);
  assert.equal(db.cardSetsStatus().arena.source, 'derived');
  // 同一份池子再来一次：集合未变
  assert.equal(db.applyArenaDiscoverPool(pool), false);

  // 池子塌缩（上游 404 只回几条）：保留上一次派生结果并计 diag
  assert.equal(db.applyArenaDiscoverPool(['CORE_1000']), false);
  const status = db.cardSetsStatus();
  assert.equal(status.arena.source, 'derived');
  assert.equal(status.arena.failures, 1);
  assert.deepEqual([...db.arenaSets()].sort(), [
    'CORE',
    'EMERALD_DREAM',
    'ESCAPEFROM_VIOLET_HOLD',
    'WILD_WEST',
  ]);
});

test('派生结果改变卡池过滤：轮换后 secretsOfClass 跟着换池', async () => {
  const dir = tmp('hm-pool-filter-');
  const secret = (id: string, dbfId: number, set: string): CardData => ({
    id,
    dbfId,
    name: id,
    cost: 2,
    type: 'SPELL',
    cardClass: 'MAGE',
    collectible: true,
    mechanics: ['SECRET'],
    set,
  });
  // 填充卡只为凑过命中闸门；两张奥秘分属「当前常量算标准」与「常量算狂野」的系列
  const filler = [
    ...cardsOfSet('WILD_WEST', 90_000, 200),
    ...cardsOfSet('CORE', 91_000, 200),
    ...cardsOfSet('EVENT', 92_000, 200),
  ];
  const newSecret = secret('NEW_S1', 1, 'CATACLYSM');
  const oldSecret = secret('OLD_S1', 2, 'WILD_WEST');
  const orig = globalThis.fetch;
  try {
    const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    db.loadFromArray([newSecret, oldSecret, ...filler]);
    assert.deepEqual(
      db.secretsOfClass('MAGE', 'standard').map((c) => c.id),
      ['NEW_S1'],
      '内置常量口径：CATACLYSM 在标准、WILD_WEST 不在',
    );

    // 官网口径改成「WILD_WEST/CORE/EVENT 才是标准」（模拟一次轮换）：同一查询必须跟着变
    globalThis.fetch = officialFetch(filler.map((c) => c.dbfId).concat(oldSecret.dbfId), 300);
    assert.equal(await db.refreshStandardSets(), true);
    assert.deepEqual([...db.standardSets()].sort(), ['CORE', 'EVENT', 'WILD_WEST']);
    assert.deepEqual(
      db.secretsOfClass('MAGE', 'standard').map((c) => c.id),
      ['OLD_S1'],
      '派生更新后奥秘候选池必须失效重算，不能吃旧缓存',
    );
  } finally {
    globalThis.fetch = orig;
  }
});

test('card-sets 缓存解码：版本不符 / 列表异常一律拒收', () => {
  const good = JSON.stringify({
    v: CARD_SETS_CACHE_VERSION,
    build: 1,
    standard: ['A', 'B', 'C'],
  });
  assert.deepEqual(decodeCardSetsCache(good)?.standard, ['A', 'B', 'C']);
  assert.equal(
    decodeCardSetsCache(JSON.stringify({ v: 99, standard: ['A', 'B', 'C'] })),
    undefined,
  );
  assert.equal(decodeCardSetsCache(JSON.stringify({ v: 1, standard: ['A'] })), undefined);
  assert.equal(decodeCardSetsCache(JSON.stringify({ v: 1 })), undefined);
  assert.equal(decodeCardSetsCache('{'), undefined);
});
