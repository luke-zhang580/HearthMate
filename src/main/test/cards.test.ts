import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ARENA_SETS_36_0, CardData, CardsDb, cardDetailsDynamic, cardDetailsLite, cardDetailsPayload, cardsLoadOnReady, isCardCacheFresh, STANDARD_SETS } from '../cards';

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 2, name: '前缀衍生物', cost: 1, type: 'MINION' },
    { id: 'BBB_002', dbfId: 3, name: '官方衍生物', cost: 2, type: 'MINION' },
    { id: 'CCC_003', dbfId: 4, name: '某魔法效果', cost: 0, type: 'ENCHANTMENT' },
  ]);
  return db;
}

test('relatedGroupsOf: 官方 childIds + token 前缀合并，排除魔法效果', () => {
  const db = makeDb();
  const f = path.join(os.tmpdir(), `hm-rel-${Date.now()}.json`);
  fs.writeFileSync(f, JSON.stringify({ children: { '1': [3, 4] }, parents: { '2': 1, '3': 1 } }));
  db.loadRelated([f]);

  // 官方 childIds 给出 BBB_002（CCC_003 是 ENCHANTMENT 被排除），前缀规则给出 AAA_001t
  const rel = db.relatedGroupsOf('AAA_001');
  assert.equal(rel.parents.length, 0);
  assert.deepEqual(rel.tokens.map((c) => c.id).sort(), ['AAA_001t', 'BBB_002']);

  // 衍生物反查母卡（parents 分组）
  const relToken = db.relatedGroupsOf('BBB_002');
  assert.deepEqual(relToken.parents.map((c) => c.id), ['AAA_001']);
  fs.rmSync(f, { force: true });
});

test('relatedGroupsOf: 无关系数据时仅前缀规则兜底', () => {
  const db = makeDb();
  const rel = db.relatedGroupsOf('AAA_001');
  assert.equal(rel.parents.length, 0);
  assert.deepEqual(rel.tokens.map((c) => c.id), ['AAA_001t']);
});

test('loadRelated: 结构非法的候选被跳过，取下一个合法文件', () => {
  const db = makeDb();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-rel-'));
  const bad1 = path.join(dir, 'bad1.json');
  const bad2 = path.join(dir, 'bad2.json');
  const good = path.join(dir, 'good.json');
  fs.writeFileSync(bad1, '{"children": {"1": [3'); // 截断 JSON
  fs.writeFileSync(bad2, JSON.stringify({ children: 'nope', parents: {} })); // 结构非法
  fs.writeFileSync(good, JSON.stringify({ children: { '1': [3] }, parents: {} }));
  db.loadRelated([bad1, bad2, good]);
  const rel = db.relatedGroupsOf('AAA_001');
  assert.ok(rel.tokens.some((c) => c.id === 'BBB_002'));
});

/* ---------- 标准过滤：白名单口径（2026 圣甲虫年） ---------- */

function secretCard(id: string, dbfId: number, set: string): CardData {
  return {
    id,
    dbfId,
    name: `奥秘-${id}`,
    cost: 2,
    type: 'SPELL',
    cardClass: 'MAGE',
    set,
    collectible: true,
    mechanics: ['SECRET'],
  };
}

test('secretsOfClass: 标准=白名单，退环境系列排除、现行系列包含', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    secretCard('LOOT_101', 101, 'LOOTAPALOOZA'), // 2018 退环境（旧黑名单已覆盖）
    secretCard('MIS_105', 102, 'WHIZBANGS_WORKSHOP'), // 2026 轮换退环境（旧黑名单漏判的关键回归用例）
    secretCard('CORE_ICC_082', 103, 'CORE_HIDDEN'), // 已移出核心的旧核心卡，不合法标准
    secretCard('END_024', 104, 'TIME_TRAVEL'), // 现行扩展（Across the Timeways）
    secretCard('CORE_EX1_287', 105, 'CORE'), // 现行核心
  ]);
  const std = db.secretsOfClass('MAGE', 'standard').map((c) => c.id).sort();
  assert.deepEqual(std, ['CORE_EX1_287', 'END_024']);
  const wild = db.secretsOfClass('MAGE', 'wild').map((c) => c.id);
  assert.equal(wild.length, 5);
});

test('STANDARD_SETS: 钉死 2026 圣甲虫年白名单全集（防止误增删）', () => {
  assert.deepEqual(
    [...STANDARD_SETS].sort(),
    [
      'CATACLYSM',
      'CORE',
      'EMERALD_DREAM',
      'ESCAPEFROM_VIOLET_HOLD',
      'EVENT',
      'THE_LOST_CITY',
      'TIME_TRAVEL',
    ],
    '白名单集合变化必须是有意的年度轮换维护，并同步更新本断言',
  );
});

test('Arena 36.0 卡池使用官方七系列白名单而非整个狂野池', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    secretCard('REV_SECRET', 201, 'REVENDRETH'),
    secretCard('WW_SECRET', 202, 'WHIZBANGS_WORKSHOP'),
    secretCard('OLD_SECRET', 203, 'LOOTAPALOOZA'),
    secretCard('CURRENT_STD_NOT_ARENA', 204, 'CATACLYSM'),
  ]);
  assert.deepEqual(
    db.secretsOfClass('MAGE', 'arena').map((card) => card.id).sort(),
    ['REV_SECRET', 'WW_SECRET'],
  );
  assert.deepEqual(db.secretsOfClass('MAGE', 'none'), []);
  assert.deepEqual(
    [...ARENA_SETS_36_0].sort(),
    [
      'BATTLE_OF_THE_BANDS',
      'CORE',
      'ESCAPEFROM_VIOLET_HOLD',
      'EVENT',
      'REVENDRETH',
      'TIME_TRAVEL',
      'WHIZBANGS_WORKSHOP',
    ],
  );
});

test('secretsOfClass: 无 set 字段的卡在标准模式被排除（白名单口径）', () => {
  const db = new CardsDb(os.tmpdir());
  const noSet = secretCard('XXX_001', 900, 'CORE');
  delete (noSet as { set?: string }).set;
  db.loadFromArray([noSet, secretCard('CORE_EX1_287', 901, 'CORE')]);
  assert.deepEqual(
    db.secretsOfClass('MAGE', 'standard').map((c) => c.id),
    ['CORE_EX1_287'],
  );
  assert.equal(db.secretsOfClass('MAGE', 'wild').length, 2);
});

/* ---------- 缓存自愈 / 状态语义 ---------- */

function jsonFetch(payload: unknown, onCall?: () => void): typeof fetch {
  return (async () => {
    onCall?.();
    return new Response(JSON.stringify(payload), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
}

const RAW_ONE_CARD = [
  {
    id: 'AAA_001',
    dbfId: 1,
    name: '卡',
    cost: 1,
    set: 'CORE',
    classes: ['HUNTER', 'PALADIN'],
  },
];

test('CardsDb.load: 缓存 JSON 损坏时删除坏文件并回源下载', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-heal-'));
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, '{"truncated": ');
  let fetches = 0;
  const orig = globalThis.fetch;
  globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => fetches++);
  try {
    const db = new CardsDb(dir);
    await db.load('zhCN');
    assert.equal(fetches, 1, '应回源下载');
    assert.equal(db.status, 'ready');
    assert.equal(db.count, 1);
    assert.deepEqual(db.get('AAA_001')?.classes, ['HUNTER', 'PALADIN']);
    // 坏文件已被有效缓存替换
    const onDisk = JSON.parse(fs.readFileSync(cache, 'utf8')) as unknown[];
    assert.ok(Array.isArray(onDisk) && onDisk.length === 1);
    assert.deepEqual((onDisk[0] as { classes?: string[] }).classes, ['HUNTER', 'PALADIN']);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 缓存 schema 非法（根非数组/缺字段）同样自愈', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-schema-'));
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify({ not: 'array' }));
  let fetches = 0;
  const orig = globalThis.fetch;
  globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => fetches++);
  try {
    const db = new CardsDb(dir);
    await db.load('zhCN');
    assert.equal(fetches, 1);
    assert.equal(db.status, 'ready');

    // 元素缺 id/dbfId 也视为损坏
    fs.writeFileSync(cache, JSON.stringify([{ name: '没有id', cost: 1 }]));
    const db2 = new CardsDb(dir);
    await db2.load('zhCN');
    assert.equal(fetches, 2);
    assert.equal(db2.status, 'ready');
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 磁盘缓存命中不进入 downloading 状态', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-hit-'));
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify(RAW_ONE_CARD));
  // 钉死 mtime 略超前：回归 Windows 时钟偏差把刚写入的缓存判成 stale 去打网
  const skew = new Date(Date.now() + 2_000);
  fs.utimesSync(cache, skew, skew);
  const orig = globalThis.fetch;
  let fetches = 0;
  globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => fetches++);
  try {
    const db = new CardsDb(dir);
    const seen: string[] = [];
    db.onChange = () => seen.push(db.status);
    await db.load('zhCN');
    assert.equal(db.status, 'ready');
    assert.equal(fetches, 0, '磁盘命中不应走网络');
    assert.ok(!seen.includes('downloading'), `磁盘命中不应出现 downloading，实际：${seen.join(',')}`);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 仅有 v5 缓存时离线仍 ready，在线升到 v6', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-v5mig-'));
  fs.writeFileSync(path.join(dir, 'cards-zhCN-v5.json'), JSON.stringify(RAW_ONE_CARD));
  const orig = globalThis.fetch;
  try {
    globalThis.fetch = (async () => {
      throw new Error('offline');
    }) as typeof fetch;
    const offline = new CardsDb(dir);
    await offline.load('zhCN');
    assert.equal(offline.status, 'ready', 'v5 离线应可用');
    assert.equal(offline.count, 1);
    assert.equal(fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')), false);

    let fetches = 0;
    globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => fetches++);
    const online = new CardsDb(dir);
    await online.load('zhCN');
    assert.equal(fetches, 1, 'v5 应当 stale 升到 v6');
    assert.equal(online.status, 'ready');
    assert.equal(fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')), true);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 切换语言下载失败且无该语言缓存时保持 error 而非 ready', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-locale-'));
  const orig = globalThis.fetch;
  let failing = false;
  globalThis.fetch = (async () => {
    if (failing) throw new Error('network down');
    return new Response(JSON.stringify(RAW_ONE_CARD), { status: 200 });
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir);
    await db.load('enUS');
    assert.equal(db.status, 'ready');

    failing = true;
    await db.load('zhCN'); // 内存中只有 enUS 数据
    assert.equal(db.status, 'error', '旧语言数据在内存也不得谎报 ready');
    assert.ok(db.error);
    assert.equal(db.count, 1, '旧数据仍保留供对局继续使用');

    // 同语言强刷失败：磁盘仍有 enUS 缓存 → 允许 ready
    await db.load('enUS', true);
    assert.equal(db.status, 'ready');
  } finally {
    globalThis.fetch = orig;
  }
});

/* ---------- refreshRelated：结构化错误暴露 ---------- */

test('refreshRelated: 成功时原子落盘并清空 lastRelatedError', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-refresh-ok-'));
  const saveTo = path.join(dir, 'sub', 'related-cards.json');
  const orig = globalThis.fetch;
  globalThis.fetch = jsonFetch({ pageCount: 1, cards: [{ id: 1, childIds: [2] }] });
  try {
    const db = makeDb();
    const ok = await db.refreshRelated(saveTo);
    assert.equal(ok, true);
    assert.equal(db.lastRelatedError, undefined);
    const onDisk = JSON.parse(fs.readFileSync(saveTo, 'utf8')) as { children: Record<string, number[]> };
    assert.deepEqual(onDisk.children['1'], [2]);
  } finally {
    globalThis.fetch = orig;
  }
});

test('refreshRelated: 抓取失败返回 false 并记录页码/尝试次数', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = (async () => {
    throw new Error('HTTP 503 (page 1)');
  }) as typeof fetch;
  try {
    const db = makeDb();
    const ok = await db.refreshRelated(path.join(os.tmpdir(), `hm-refresh-fail-${Date.now()}.json`));
    assert.equal(ok, false);
    assert.ok(db.lastRelatedError);
    assert.equal(db.lastRelatedError!.page, 1);
    assert.ok((db.lastRelatedError!.attempts ?? 0) >= 2, '应有页级重试');
    assert.match(db.lastRelatedError!.message, /page 1/);
  } finally {
    globalThis.fetch = orig;
  }
});

/* ---------- 下载超时 ---------- */

/** 永不返回数据、但会响应 AbortSignal 的假 fetch（真实 fetch 被 abort 时以 AbortError 拒绝） */
function hangingFetch(): typeof fetch {
  return ((_input: unknown, init?: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      const signal = init?.signal;
      if (!signal) return;
      const abort = () => reject(new DOMException('This operation was aborted', 'AbortError'));
      if (signal.aborted) abort();
      else signal.addEventListener('abort', abort, { once: true });
    })) as typeof fetch;
}

test('CardsDb.load: 下载超时后结束且不挂起', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = hangingFetch();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-to-'));
  const db = new CardsDb(dir, { fetchTimeoutMs: 40 });
  try {
    await db.load('zhCN', true);
    assert.equal(db.status, 'error');
    assert.ok(db.error);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 并发切换语言时旧 generation 响应不能覆盖新语言', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-generation-'));
  const orig = globalThis.fetch;
  const pending = new Map<string, (response: Response) => void>();
  globalThis.fetch = ((input: string | URL | Request) =>
    new Promise<Response>((resolve) => {
      const locale = String(input).includes('/zhCN/') ? 'zhCN' : 'enUS';
      pending.set(locale, resolve);
    })) as typeof fetch;
  try {
    const db = new CardsDb(dir);
    const oldLoad = db.load('zhCN', true);
    const newLoad = db.load('enUS', true);
    pending.get('enUS')!(
      new Response(
        JSON.stringify([{ id: 'EN_001', dbfId: 2, name: 'New', cost: 1, mechanics: ['BATTLECRY'] }]),
        { status: 200 },
      ),
    );
    await newLoad;
    pending.get('zhCN')!(
      new Response(
        JSON.stringify([{ id: 'ZH_001', dbfId: 1, name: '旧', cost: 1, mechanics: ['SECRET'] }]),
        { status: 200 },
      ),
    );
    await oldLoad;

    assert.equal(db.locale, 'enUS');
    assert.equal(db.status, 'ready');
    assert.equal(db.get('EN_001')?.name, 'New');
    assert.equal(db.get('ZH_001'), undefined, '晚到的旧响应不得重建内存索引');
    assert.equal(
      fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')),
      false,
      '旧 generation 也不得覆盖同语言磁盘缓存',
    );
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: mechanics/races 等嵌套数组类型非法时缓存与下载都被拒绝', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-deep-schema-'));
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(
    cache,
    JSON.stringify([{ id: 'BAD_1', dbfId: 1, name: '坏缓存', cost: 1, mechanics: ['OK', 2] }]),
  );
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => calls++);
  try {
    const healed = new CardsDb(dir);
    await healed.load('zhCN');
    assert.equal(calls, 1);
    assert.equal(healed.get('AAA_001')?.name, '卡');

    globalThis.fetch = jsonFetch([
      { id: 'BAD_2', dbfId: 2, name: '坏下载', cost: 1, races: 'BEAST' },
    ]);
    const rejected = new CardsDb(fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-deep-download-')));
    await rejected.load('zhCN', true);
    assert.equal(rejected.status, 'error');
    assert.equal(rejected.count, 0);
    assert.match(rejected.error ?? '', /invalid races/);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 过期缓存先可用，刷新失败继续保留旧数据', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-stale-'));
  const cache = path.join(dir, 'cards-zhCN-v6.json');
  fs.writeFileSync(cache, JSON.stringify(RAW_ONE_CARD));
  const old = new Date(Date.now() - 60_000);
  fs.utimesSync(cache, old, old);
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    throw new Error('offline');
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir, { cacheTtlMs: 10 });
    const seen: string[] = [];
    db.onChange = () => seen.push(db.status);
    await db.load('zhCN');
    assert.equal(calls, 1, '过期缓存应触发后台刷新');
    assert.equal(db.status, 'ready');
    assert.equal(db.get('AAA_001')?.name, '卡');
    assert.equal(fs.existsSync(cache), true);
    assert.equal(seen[0], 'ready', 'stale-while-revalidate 期间旧缓存应立即可用');
  } finally {
    globalThis.fetch = orig;
  }
});

test('loadRelated: 更新的内置快照可越过旧用户缓存，空用户文件不遮蔽', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-freshness-'));
  const user = path.join(dir, 'user.json');
  const builtin = path.join(dir, 'builtin.json');
  fs.writeFileSync(user, JSON.stringify({ children: { '1': [2] }, parents: {} }));
  fs.writeFileSync(builtin, JSON.stringify({ children: { '1': [3] }, parents: {} }));
  const old = new Date(Date.now() - 60_000);
  const fresh = new Date();
  fs.utimesSync(user, old, old);
  fs.utimesSync(builtin, fresh, fresh);

  const db = makeDb();
  db.loadRelated([user, builtin]);
  assert.equal(db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'), true);

  fs.writeFileSync(user, JSON.stringify({ children: {}, parents: {} }));
  fs.utimesSync(user, new Date(Date.now() + 60_000), new Date(Date.now() + 60_000));
  db.loadRelated([user, builtin]);
  assert.equal(
    db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'),
    true,
    '空的高优先级文件不得遮蔽后续有效快照',
  );
});

test('refreshRelated: 非法远端结构失败且不覆盖已加载关系或旧磁盘文件', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-preserve-'));
  const current = path.join(dir, 'current.json');
  const saveTo = path.join(dir, 'saved.json');
  fs.writeFileSync(current, JSON.stringify({ children: { '1': [3] }, parents: {} }));
  fs.writeFileSync(saveTo, 'old-on-disk');
  const db = makeDb();
  db.loadRelated([current]);

  const orig = globalThis.fetch;
  globalThis.fetch = jsonFetch({ pageCount: 1, cards: [{ id: 1, childIds: ['bad'] }] });
  try {
    const ok = await db.refreshRelated(saveTo);
    assert.equal(ok, false);
    assert.equal(db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'), true);
    assert.equal(fs.readFileSync(saveTo, 'utf8'), 'old-on-disk');
  } finally {
    globalThis.fetch = orig;
  }
});

test('refreshRelated: 写盘失败时不提前切换内存关系', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-write-fail-'));
  const current = path.join(dir, 'current.json');
  const saveTo = path.join(dir, 'saved.json');
  fs.writeFileSync(current, JSON.stringify({ children: { '1': [3] }, parents: {} }));
  fs.writeFileSync(saveTo, 'old-on-disk');
  const db = makeDb();
  db.loadRelated([current]);
  const origFetch = globalThis.fetch;
  globalThis.fetch = jsonFetch({ pageCount: 1, cards: [{ id: 1, childIds: [2] }] });
  const mutableFs = require('node:fs') as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((from, to) => {
    if (String(to) === saveTo) throw new Error('write denied');
    return originalRename(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.equal(await db.refreshRelated(saveTo), false);
    assert.equal(db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'), true);
    assert.equal(fs.readFileSync(saveTo, 'utf8'), 'old-on-disk');
  } finally {
    mutableFs.renameSync = originalRename;
    globalThis.fetch = origFetch;
  }
});

test('loadRelated: 未来 mtime 钳制为当前时间而非降为最旧', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-future-'));
  const user = path.join(dir, 'user.json');
  const builtin = path.join(dir, 'builtin.json');
  fs.writeFileSync(user, JSON.stringify({ children: { '1': [3] }, parents: {} }));
  fs.writeFileSync(builtin, JSON.stringify({ children: { '1': [2] }, parents: {} }));
  const old = new Date(Date.now() - 60_000);
  const future = new Date(Date.now() + 60_000);
  fs.utimesSync(builtin, old, old);
  fs.utimesSync(user, future, future);
  const db = makeDb();
  db.loadRelated([user, builtin]);
  assert.equal(db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'), true);
});

test('isCardCacheFresh：TTL 内与时钟略超前都算新鲜', () => {
  const now = 1_000_000;
  assert.equal(isCardCacheFresh(now - 1000, now, 10_000), true);
  assert.equal(isCardCacheFresh(now - 20_000, now, 10_000), false);
  assert.equal(isCardCacheFresh(now + 50, now, 10_000), true);
  assert.equal(isCardCacheFresh(now, now, 0), false);
  assert.equal(isCardCacheFresh(now - 1, now, Number.NaN), true);
  assert.equal(cardsLoadOnReady(false, false), true);
  assert.equal(cardsLoadOnReady(true, true), true);
  assert.equal(cardsLoadOnReady(true, false), false);
});

test('cardDetailsLite：缺攻血与空关键词不占位', () => {
  assert.deepEqual(cardDetailsLite({ id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL', rarity: 'COMMON' }), {
    cardId: 'CS2_029',
    name: 'Fireball',
    cost: 4,
    type: 'SPELL',
    rarity: 'COMMON',
  });
  assert.deepEqual(
    cardDetailsLite({
      id: 'EX1_116',
      name: 'Leeroy',
      cost: 5,
      type: 'MINION',
      attack: 6,
      health: 2,
      mechanics: ['CHARGE', 'BATTLECRY'],
    }),
    {
      cardId: 'EX1_116',
      name: 'Leeroy',
      cost: 5,
      type: 'MINION',
      attack: 6,
      health: 2,
      mechanics: ['CHARGE', 'BATTLECRY'],
    },
  );
  assert.equal('mechanics' in cardDetailsLite({ id: 'X', name: 'n', cost: 1, mechanics: [] }), false);
});

test('cardDetailsDynamic：无池 null；lite 化并省略空字段', () => {
  assert.equal(cardDetailsDynamic(null), null);
  const out = cardDetailsDynamic({
    kind: 'drawpool',
    cards: [{ id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL' }],
    unknownCount: 2,
    branches: [{ label: 'A', cards: [{ id: 'X', name: 'n', cost: 1 }], costBuckets: { '1': 1 } }],
  });
  assert.equal(out?.kind, 'drawpool');
  assert.equal(out?.unknownCount, 2);
  assert.equal(out?.cards[0].cardId, 'CS2_029');
  assert.equal(out?.branches?.[0].label, 'A');
  assert.equal('oracleKind' in (out ?? {}), false);
});

test('cardDetailsPayload：无卡为 null；parents/tokens lite 化', () => {
  const fireball = { id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL' };
  assert.deepEqual(
    cardDetailsPayload({
      card: null,
      parents: [fireball],
      related: [],
      dynamic: null,
    }),
    {
      card: null,
      parents: [cardDetailsLite(fireball)],
      related: [],
      goldImage: undefined,
      dynamic: null,
    },
  );
});
