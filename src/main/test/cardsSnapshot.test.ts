import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { CardsDb } from '../cards';
import {
  CARDS_SNAPSHOT_VERSION,
  cardsSnapshotFileName,
  decodeCardsSnapshot,
  encodeCardsSnapshot,
  mapHsjsonCards,
  parseHsjsonBuild,
} from '../cardsSnapshot';

const RAW_CARDS = [
  {
    id: 'AAA_001',
    dbfId: 1,
    name: '火球术',
    cost: 4,
    set: 'CORE',
    type: 'SPELL',
    collectible: true,
    classes: ['MAGE'],
    attack: 0,
    races: ['DRAGON'],
    isBattlegroundsPoolMinion: true,
    techLevel: 3,
    counterpartCards: [42],
  },
];

/** 真实 /v1/latest/ 目录索引的形态（tree 生成的 HTML，首条链接即该 build 根目录） */
const LATEST_INDEX_HTML =
  '<html><body><h1>HearthstoneJSON</h1><p>\n' +
  '<a href="/v1/251952">/v1/251952</a><br>\n' +
  '├── <a href="/v1/251952/all/cards.json">cards.json</a><br>\n' +
  '</p></body></html>';

function snapshotGz(locale: string, build: number, cards = mapHsjsonCards([...RAW_CARDS])): Buffer {
  return zlib.gzipSync(
    Buffer.from(
      encodeCardsSnapshot({
        v: CARDS_SNAPSHOT_VERSION,
        locale,
        build,
        generatedAt: '2026-09-19',
        cards,
      }),
      'utf8',
    ),
  );
}

function writeBundled(dir: string, locale: string, build: number): void {
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, cardsSnapshotFileName(locale)), snapshotGz(locale, build));
}

interface FetchLog {
  index: number;
  cards: number;
}

/** 按 URL 分流的 fetch 桩：目录索引给 build 号，cards.json 给卡表；两者分别计数 */
function routedFetch(
  log: FetchLog,
  opts: { build?: number | null; cards?: unknown; cardsFails?: boolean } = {},
): typeof fetch {
  return (async (url: string) => {
    if (url.endsWith('/v1/latest/')) {
      log.index++;
      if (opts.build === null) throw new Error('offline');
      const body =
        opts.build === undefined
          ? LATEST_INDEX_HTML
          : LATEST_INDEX_HTML.replaceAll('251952', String(opts.build));
      return new Response(body, { status: 200 });
    }
    log.cards++;
    if (opts.cardsFails) throw new Error('offline');
    return new Response(JSON.stringify(opts.cards ?? RAW_CARDS), { status: 200 });
  }) as unknown as typeof fetch;
}

function tmp(prefix: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('parseHsjsonBuild: 从目录索引与 302 Location 取 build，杂串返回 undefined', () => {
  assert.equal(parseHsjsonBuild(LATEST_INDEX_HTML), 251952);
  assert.equal(parseHsjsonBuild('https://api.hearthstonejson.com/v1/251952/'), 251952);
  assert.equal(parseHsjsonBuild('/v1/latest/zhCN/cards.json'), undefined);
  assert.equal(parseHsjsonBuild('no build here'), undefined);
});

test('内置快照编解码：裁剪口径与在线下载一致，版本/语言不符一律拒收', () => {
  const cards = mapHsjsonCards([...RAW_CARDS]);
  assert.deepEqual(cards[0], {
    id: 'AAA_001',
    dbfId: 1,
    name: '火球术',
    cost: 4,
    type: 'SPELL',
    rarity: undefined,
    cardClass: undefined,
    classes: ['MAGE'],
    set: 'CORE',
    collectible: true,
    mechanics: undefined,
    entourage: undefined,
    spellSchool: undefined,
    techLevel: 3,
    races: ['DRAGON'],
    bgPool: true,
    attack: 0,
    counterpartDbfId: 42,
  });

  const text = encodeCardsSnapshot({
    v: CARDS_SNAPSHOT_VERSION,
    locale: 'zhCN',
    build: 251952,
    generatedAt: '2026-09-19',
    cards,
  });
  assert.equal(decodeCardsSnapshot(text)?.build, 251952);
  assert.equal(decodeCardsSnapshot(text.replace('"v":1', '"v":99')), undefined);
  assert.equal(decodeCardsSnapshot('{'), undefined);
  assert.equal(decodeCardsSnapshot(JSON.stringify({ v: 1, locale: 'zhCN', build: 1 })), undefined);
});

test('D1 首装离线：无缓存时先用随包快照置 ready 并标 source=bundled，不进 downloading', async () => {
  const dir = tmp('hm-snap-cold-');
  const bundled = path.join(dir, 'data');
  writeBundled(bundled, 'zhCN', 251952);
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: null, cardsFails: true });
  try {
    const db = new CardsDb(path.join(dir, 'cache'), {
      bundledDir: bundled,
      downloadRetryBaseDelayMs: 1,
    });
    const seen: string[] = [];
    db.onChange = () => seen.push(db.status);
    await db.load('zhCN');
    assert.equal(db.status, 'ready', '离线首装必须能用随包快照顶上');
    assert.equal(db.source, 'bundled');
    assert.equal(db.build, 251952);
    assert.equal(db.nameOf('AAA_001'), '火球术', '不再整屏原始 cardId');
    assert.ok(!seen.includes('downloading'), `快照命中不应闪 downloading：${seen.join(',')}`);
  } finally {
    globalThis.fetch = orig;
  }
});

test('D1：随包快照 build 落后时后台仍拉最新，来源翻到 network 并落成用户缓存', async () => {
  const dir = tmp('hm-snap-refresh-');
  const bundled = path.join(dir, 'data');
  const cacheDir = path.join(dir, 'cache');
  writeBundled(bundled, 'zhCN', 251000);
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: 251952 });
  try {
    const db = new CardsDb(cacheDir, { bundledDir: bundled });
    await db.load('zhCN');
    assert.equal(db.status, 'ready');
    assert.equal(db.source, 'network', 'build 落后必须继续拉最新');
    assert.equal(db.build, 251952);
    assert.equal(log.cards, 1);
    assert.ok(fs.existsSync(path.join(cacheDir, 'cards-zhCN-v6.json')));
    const meta = JSON.parse(
      fs.readFileSync(path.join(cacheDir, 'cards-zhCN-v6.meta.json'), 'utf8'),
    ) as { build?: number };
    assert.equal(meta.build, 251952, '缓存元数据必须记下 build，供下次启动比对');
  } finally {
    globalThis.fetch = orig;
  }
});

test('D1：随包快照 build 已是最新时不下 40 MB 卡表，直接落成用户缓存', async () => {
  const dir = tmp('hm-snap-current-');
  const bundled = path.join(dir, 'data');
  const cacheDir = path.join(dir, 'cache');
  writeBundled(bundled, 'zhCN', 251952);
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: 251952 });
  try {
    const db = new CardsDb(cacheDir, { bundledDir: bundled });
    await db.load('zhCN');
    assert.equal(db.source, 'bundled');
    assert.equal(log.cards, 0, 'build 相等就不该重下整份卡表');
    assert.ok(fs.existsSync(path.join(cacheDir, 'cards-zhCN-v6.json')), '快照应落成用户缓存');
  } finally {
    globalThis.fetch = orig;
  }
});

test('D2：build 号变化即失效，不再等 7 天 mtime TTL', async () => {
  const dir = tmp('hm-build-stale-');
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify(mapHsjsonCards([...RAW_CARDS])));
  fs.writeFileSync(
    path.join(dir, 'cards-zhCN-v6.meta.json'),
    JSON.stringify({ v: 1, build: 251000, fetchedAt: Date.now() }),
  );
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: 251952 });
  try {
    const db = new CardsDb(dir);
    await db.load('zhCN');
    assert.equal(log.index, 1, '下载前先取 build 号');
    assert.equal(log.cards, 1, '刚写的缓存（mtime 新鲜）也必须因 build 变化而刷新');
    assert.equal(db.build, 251952);
  } finally {
    globalThis.fetch = orig;
  }
});

test('D2：build 号相同则不下载，哪怕 mtime 已超过 7 天 TTL', async () => {
  const dir = tmp('hm-build-fresh-');
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify(mapHsjsonCards([...RAW_CARDS])));
  const old = new Date(Date.now() - 30 * 24 * 3600 * 1000);
  fs.utimesSync(cache, old, old);
  fs.writeFileSync(
    path.join(dir, 'cards-zhCN-v6.meta.json'),
    JSON.stringify({ v: 1, build: 251952, fetchedAt: old.getTime() }),
  );
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: 251952 });
  try {
    const db = new CardsDb(dir);
    await db.load('zhCN');
    assert.equal(db.status, 'ready');
    assert.equal(log.cards, 0, 'build 未变就不该因为 mtime 超龄重下');
  } finally {
    globalThis.fetch = orig;
  }
});

test('D2：探测不到 build（离线/上游改版）时回落 mtime TTL，不至于每次启动重下', async () => {
  const dir = tmp('hm-build-probe-fail-');
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify(mapHsjsonCards([...RAW_CARDS])));
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: null });
  try {
    const fresh = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    await fresh.load('zhCN');
    assert.equal(fresh.status, 'ready');
    assert.equal(log.cards, 0, '新鲜 mtime + 探测失败 → 不下载');

    const stale = new Date(Date.now() - 30 * 24 * 3600 * 1000);
    fs.utimesSync(cache, stale, stale);
    const aged = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    await aged.load('zhCN');
    assert.equal(log.cards, 1, '超龄 mtime + 探测失败 → 仍按老口径尝试下载');
    assert.equal(aged.status, 'ready', '下载失败但旧缓存在内存，不得降级');
  } finally {
    globalThis.fetch = orig;
  }
});

test('D1：快照语言不符 / 文件损坏时静默回落网络，不把错语言卡名顶上去', async () => {
  const dir = tmp('hm-snap-bad-');
  const bundled = path.join(dir, 'data');
  fs.mkdirSync(bundled, { recursive: true });
  // 语言标签对不上的快照
  fs.writeFileSync(path.join(bundled, cardsSnapshotFileName('zhCN')), snapshotGz('enUS', 251952));
  const orig = globalThis.fetch;
  const log: FetchLog = { index: 0, cards: 0 };
  globalThis.fetch = routedFetch(log, { build: 251952 });
  try {
    const db = new CardsDb(path.join(dir, 'cache'), { bundledDir: bundled });
    await db.load('zhCN');
    assert.equal(db.source, 'network');
    assert.equal(log.cards, 1);

    // 非 gzip 的垃圾文件
    fs.writeFileSync(path.join(bundled, cardsSnapshotFileName('enUS')), 'not gzip');
    const db2 = new CardsDb(path.join(dir, 'cache2'), { bundledDir: bundled });
    await db2.load('enUS');
    assert.equal(db2.source, 'network');
  } finally {
    globalThis.fetch = orig;
  }
});
