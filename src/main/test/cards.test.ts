import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  ARENA_SENTINEL_MIN_NEW_SET_CARDS,
  ARENA_SETS_36_0,
  arenaSetsSentinel,
  CardData,
  CardsDb,
  cardDetailsDynamic,
  cardDetailsLite,
  cardDetailsPayload,
  cardsLoadOnReady,
  isCardCacheFresh,
  KNOWN_COLLECTIBLE_SETS_2026_08,
  STANDARD_SETS,
} from '../cards';
import { fetchWithPolicy, HEARTHMATE_USER_AGENT, HttpStatusError } from '../fetchSafe';
import { cardsDb } from './fixtures/cards';

function makeDb(): CardsDb {
  return cardsDb([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 2, name: '前缀衍生物', cost: 1, type: 'MINION' },
    { id: 'BBB_002', dbfId: 3, name: '官方衍生物', cost: 2, type: 'MINION' },
    { id: 'CCC_003', dbfId: 4, name: '某魔法效果', cost: 0, type: 'ENCHANTMENT' },
  ]);
}

test('getRootCardId: counterpart / deckDuplicate 指到根卡', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CS2_029', dbfId: 315, name: 'Fireball', cost: 4 },
    { id: 'LEG_FB', dbfId: 99901, name: 'Fireball reprint', cost: 4, counterpartDbfId: 315 },
    { id: 'SIG_FB', dbfId: 99902, name: 'Fireball sig', cost: 4, deckDuplicateDbfId: 315 },
  ]);
  assert.equal(db.getRootCardId('LEG_FB'), 'CS2_029');
  assert.equal(db.getRootCardId('SIG_FB'), 'CS2_029');
  assert.equal(db.getRootCardId('CS2_029'), 'CS2_029');
  assert.equal(db.getRootCardId('MISSING'), 'MISSING');
});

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
  assert.deepEqual(
    relToken.parents.map((c) => c.id),
    ['AAA_001'],
  );
  fs.rmSync(f, { force: true });
});

test('getByAlias / relatedGroupsOf：CORE_ 解包键对上基础 id', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CORE_NEW1_031', dbfId: 1, name: '动物伙伴', cost: 3, type: 'SPELL' },
    { id: 'CORE_NEW1_034', dbfId: 2, name: '霍弗', cost: 3, type: 'MINION' },
    { id: 'CORE_FOO_1t', dbfId: 3, name: '前缀衍生物', cost: 1, type: 'MINION' },
  ]);
  db.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { NEW1_031: ['NEW1_034'] },
    groups: {},
  });
  assert.equal(db.getByAlias('NEW1_031')?.id, 'CORE_NEW1_031');
  assert.equal(db.getByAlias('VAN_NEW1_034')?.id, 'CORE_NEW1_034');
  const rel = db.relatedGroupsOf('CORE_NEW1_031');
  assert.ok(rel.tokens.some((c) => c.id === 'CORE_NEW1_034'));
  const prefix = db.relatedGroupsOf('FOO_1');
  assert.ok(prefix.tokens.some((c) => c.id === 'CORE_FOO_1t'));
});

test('relatedGroupsOf: Firestone RELATED_CARDS 并入 tokens，DARK_GIFTS 可查询', () => {
  const db = makeDb();
  db.loadFromArray([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 2, name: '前缀衍生物', cost: 1, type: 'MINION' },
    { id: 'EDR_100t', dbfId: 10, name: '惊醒', cost: 0, type: 'SPELL' },
    { id: 'EDR_456', dbfId: 11, name: '暗骑', cost: 3, type: 'MINION' },
  ]);
  db.loadFirestonePack({
    version: '18.13.9',
    extractedAt: 1,
    related: { EDR_456: ['EDR_100t', 'AAA_001t'] },
    groups: { DARK_GIFTS: ['EDR_100t'] },
  });
  assert.equal(db.isDarkGift('EDR_100t'), true);
  assert.equal(db.isDarkGift('CORE_EDR_100t'), true);
  assert.equal(db.poolLooksLikeDarkGifts(['EDR_100t']), true);
  assert.ok(db.firestoneRelatedIds('CORE_EDR_456').includes('EDR_100t'));
  const rel = db.relatedGroupsOf('EDR_456');
  assert.ok(rel.tokens.some((c) => c.id === 'EDR_100t'));
  assert.ok(rel.tokens.some((c) => c.id === 'AAA_001t'));
  const parents = db.relatedGroupsOf('EDR_100t').parents;
  assert.ok(parents.some((c) => c.id === 'EDR_456'));
});

test('relatedGroupsOf: 无关系数据时仅前缀规则兜底', () => {
  const db = makeDb();
  const rel = db.relatedGroupsOf('AAA_001');
  assert.equal(rel.parents.length, 0);
  assert.deepEqual(
    rel.tokens.map((c) => c.id),
    ['AAA_001t'],
  );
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
  const std = db
    .secretsOfClass('MAGE', 'standard')
    .map((c) => c.id)
    .sort();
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
    db
      .secretsOfClass('MAGE', 'arena')
      .map((card) => card.id)
      .sort(),
    ['REV_SECRET', 'WW_SECRET'],
  );
  assert.deepEqual(db.secretsOfClass('MAGE', 'none'), []);
  assert.deepEqual([...ARENA_SETS_36_0].sort(), [
    'BATTLE_OF_THE_BANDS',
    'CORE',
    'ESCAPEFROM_VIOLET_HOLD',
    'EVENT',
    'REVENDRETH',
    'TIME_TRAVEL',
    'WHIZBANGS_WORKSHOP',
  ]);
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

/**
 * D2 的 build 探测走 GET /v1/latest/。下面这些用例考察的是缓存自愈 / TTL / 重试口径，
 * 因此一律给探测一个解析不出 build 的空响应——过期判定回落 mtime TTL，与改造前语义一致；
 * build 号本身的过期判定由 cardsSnapshot.test.ts 覆盖。
 */
function isBuildProbe(input: unknown): boolean {
  return String(input).endsWith('/v1/latest/');
}

function buildProbeResponse(): Response {
  return new Response('', { status: 200 });
}

function jsonFetch(payload: unknown, onCall?: () => void): typeof fetch {
  return (async (input: unknown) => {
    if (isBuildProbe(input)) return buildProbeResponse();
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
    assert.ok(
      !seen.includes('downloading'),
      `磁盘命中不应出现 downloading，实际：${seen.join(',')}`,
    );
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 下载阶段广播真实字节进度，完成后只保留卡牌数', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-progress-'));
  const text = JSON.stringify(RAW_ONE_CARD);
  const bytes = Buffer.from(text);
  const orig = globalThis.fetch;
  globalThis.fetch = (async () => {
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(bytes.subarray(0, 3));
        controller.enqueue(bytes.subarray(3));
        controller.close();
      },
    });
    return new Response(body, {
      status: 200,
      headers: { 'content-length': String(bytes.length) },
    });
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir);
    const seen: { received?: number; total?: number }[] = [];
    db.onChange = () => {
      if (db.status === 'downloading') {
        seen.push({ received: db.downloadedBytes, total: db.totalBytes });
      }
    };
    await db.load('zhCN');
    assert.ok(
      seen.some((p) => p.received === bytes.length && p.total === bytes.length),
      `应广播完成字节，实际 ${JSON.stringify(seen)}`,
    );
    assert.equal(db.status, 'ready');
    assert.equal(db.count, 1);
    assert.equal(db.downloadedBytes, undefined);
    assert.equal(db.totalBytes, undefined);
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.load: 仅有 v5 缓存时离线仍 ready，在线升到 v6 并清掉 v5 遗留', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-v5mig-'));
  const legacy = path.join(dir, 'cards-zhCN-v5.json');
  fs.writeFileSync(legacy, JSON.stringify(RAW_ONE_CARD));
  const orig = globalThis.fetch;
  try {
    globalThis.fetch = (async () => {
      throw new Error('offline');
    }) as typeof fetch;
    const offline = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    await offline.load('zhCN');
    assert.equal(offline.status, 'ready', 'v5 离线应可用');
    assert.equal(offline.count, 1);
    assert.equal(fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')), false);
    assert.equal(fs.existsSync(legacy), true, '升级失败时 v5 必须保留（离线兜底）');

    let fetches = 0;
    globalThis.fetch = jsonFetch(RAW_ONE_CARD, () => fetches++);
    const online = new CardsDb(dir);
    await online.load('zhCN');
    assert.equal(fetches, 1, 'v5 应当 stale 升到 v6');
    assert.equal(online.status, 'ready');
    assert.equal(fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')), true);
    assert.equal(
      fs.existsSync(legacy),
      false,
      'v6 写盘成功后必须删除 v5 遗留，防止 v6 损坏时缺 attack 字段的旧缓存复活',
    );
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
    const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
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
    const onDisk = JSON.parse(fs.readFileSync(saveTo, 'utf8')) as {
      children: Record<string, number[]>;
    };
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
    const ok = await db.refreshRelated(
      path.join(os.tmpdir(), `hm-refresh-fail-${Date.now()}.json`),
    );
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
  const db = new CardsDb(dir, { fetchTimeoutMs: 40, downloadRetryBaseDelayMs: 1 });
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
    isBuildProbe(input)
      ? Promise.resolve(buildProbeResponse())
      : new Promise<Response>((resolve) => {
          const locale = String(input).includes('/zhCN/') ? 'zhCN' : 'enUS';
          pending.set(locale, resolve);
        })) as typeof fetch;
  try {
    const db = new CardsDb(dir);
    const oldLoad = db.load('zhCN', true);
    const newLoad = db.load('enUS', true);
    pending.get('enUS')!(
      new Response(
        JSON.stringify([
          { id: 'EN_001', dbfId: 2, name: 'New', cost: 1, mechanics: ['BATTLECRY'] },
        ]),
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
  globalThis.fetch = (async (input: unknown) => {
    if (isBuildProbe(input)) return buildProbeResponse();
    calls++;
    throw new Error('offline');
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir, { cacheTtlMs: 10, downloadRetryBaseDelayMs: 1 });
    const seen: string[] = [];
    db.onChange = () => seen.push(db.status);
    await db.load('zhCN');
    assert.equal(calls, 3, '过期缓存应触发后台刷新；传输失败按策略重试 3 次（P2-21c）');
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
  assert.equal(
    db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'),
    true,
  );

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
    assert.equal(
      db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'),
      true,
    );
    assert.equal(fs.readFileSync(saveTo, 'utf8'), 'old-on-disk');
  } finally {
    globalThis.fetch = orig;
  }
});

test('refreshRelated: 写盘失败时内存已切换到新关系，旧磁盘文件保留并记录 relatedPersistError（D-03）', async () => {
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
    // 抓取成功即生效：写盘只是 best-effort，不再因落盘失败丢掉整份下载
    assert.equal(await db.refreshRelated(saveTo), true);
    assert.equal(db.lastRelatedError, undefined);
    assert.match(db.relatedPersistError ?? '', /write denied/);
    assert.equal(
      db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'),
      false,
      '内存已切换到新关系（1 → [2]），旧关系 1 → [3] 不再存在',
    );
    assert.equal(fs.readFileSync(saveTo, 'utf8'), 'old-on-disk', '原子写失败不得破坏旧文件');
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
  assert.equal(
    db.relatedGroupsOf('AAA_001').tokens.some((c) => c.id === 'BBB_002'),
    true,
  );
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
  assert.deepEqual(
    cardDetailsLite({ id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL', rarity: 'COMMON' }),
    {
      cardId: 'CS2_029',
      name: 'Fireball',
      cost: 4,
      type: 'SPELL',
      rarity: 'COMMON',
    },
  );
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
  assert.equal(
    'mechanics' in cardDetailsLite({ id: 'X', name: 'n', cost: 1, mechanics: [] }),
    false,
  );
});

test('cardDetailsDynamic：无池 null；lite 化并省略空字段', () => {
  assert.equal(cardDetailsDynamic(null), null);
  const out = cardDetailsDynamic({
    kind: 'drawpool',
    cards: [{ id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL' }],
    unknownCount: 2,
    affectKind: 'costReduce',
    branches: [{ label: 'A', cards: [{ id: 'X', name: 'n', cost: 1 }], costBuckets: { '1': 1 } }],
  });
  assert.equal(out?.kind, 'drawpool');
  assert.equal(out?.unknownCount, 2);
  assert.equal(out?.affectKind, 'costReduce');
  assert.equal(out?.cards[0].cardId, 'CS2_029');
  assert.equal(out?.branches?.[0].label, 'A');
  assert.equal('oracleKind' in (out ?? {}), false);
});

/* ---------- 统一网络口径（P2-21c / P2-20a）：UA + 指数退避重试 ---------- */

test('CardsDb.download: 带 User-Agent，瞬时失败按指数退避重试后成功', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-retry-'));
  const orig = globalThis.fetch;
  let calls = 0;
  const seenUa: (string | undefined)[] = [];
  globalThis.fetch = (async (input: unknown, init?: RequestInit) => {
    if (isBuildProbe(input)) return buildProbeResponse();
    calls++;
    seenUa.push((init?.headers as Record<string, string> | undefined)?.['User-Agent']);
    if (calls < 3) throw new Error('ECONNRESET');
    return new Response(JSON.stringify(RAW_ONE_CARD), { status: 200 });
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
    await db.load('zhCN', true);
    assert.equal(db.status, 'ready');
    assert.equal(calls, 3, '前两次传输失败应自动重试');
    assert.ok(
      seenUa.every((ua) => ua === HEARTHMATE_USER_AGENT),
      `每次请求都应带统一 UA，实际：${seenUa.join(',')}`,
    );
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchWithPolicy: 非 2xx 抛 HttpStatusError 且按策略重试，耗尽后抛最后错误', async () => {
  let calls = 0;
  const failing = await fetchWithPolicy('https://example.invalid/x', {
    fetchFn: async () => {
      calls++;
      return new Response('down', { status: 503 });
    },
    maxAttempts: 3,
    retryBaseDelayMs: 1,
  }).then(
    () => null,
    (e: unknown) => e,
  );
  assert.ok(failing instanceof HttpStatusError);
  assert.equal((failing as HttpStatusError).status, 503);
  assert.match((failing as HttpStatusError).message, /HTTP 503/);
  assert.equal(calls, 3);

  calls = 0;
  const ok = await fetchWithPolicy('https://example.invalid/y', {
    fetchFn: async () => {
      calls++;
      if (calls === 1) throw new Error('ECONNRESET');
      return new Response('ok', { status: 200 });
    },
    maxAttempts: 2,
    retryBaseDelayMs: 1,
  });
  assert.equal(await ok.text(), 'ok');
  assert.equal(calls, 2);
});

/* ---------- token 前缀反向索引（P2-21a）：行为等价 + 随 index() 重建 ---------- */

test('relatedGroupsOf: CORE_/VAN_ 前缀剥离后仍命中 token（反向索引口径）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CORE_AAA_001', dbfId: 11, name: '核心版母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 12, name: '原版衍生物', cost: 1, type: 'MINION' },
    { id: 'VAN_BBB_002', dbfId: 13, name: '经典版母卡', cost: 2 },
    { id: 'BBB_002t3', dbfId: 14, name: '经典衍生物', cost: 1, type: 'MINION' },
    { id: 'BBB_002tENCH', dbfId: 15, name: '魔法效果', cost: 0, type: 'ENCHANTMENT' },
  ]);
  assert.deepEqual(
    db.relatedGroupsOf('CORE_AAA_001').tokens.map((c) => c.id),
    ['AAA_001t'],
  );
  assert.deepEqual(
    db.relatedGroupsOf('VAN_BBB_002').tokens.map((c) => c.id),
    ['BBB_002t3'],
    '魔法效果不得进入 token 分组',
  );
  // 自身不算自己的 token
  assert.deepEqual(db.relatedGroupsOf('AAA_001t').tokens, []);
});

test('relatedGroupsOf: loadFromArray 重建后索引不残留旧卡', () => {
  const db = makeDb();
  assert.deepEqual(
    db.relatedGroupsOf('AAA_001').tokens.map((c) => c.id),
    ['AAA_001t'],
  );
  db.loadFromArray([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t9', dbfId: 21, name: '新衍生物', cost: 2, type: 'MINION' },
  ]);
  assert.deepEqual(
    db.relatedGroupsOf('AAA_001').tokens.map((c) => c.id),
    ['AAA_001t9'],
    '旧索引中的 AAA_001t 不得残留',
  );
});

/* ---------- ARENA_SETS 赛季过期哨兵（P1-6b） ---------- */

function collectible(id: string, dbfId: number, set: string): CardData {
  return { id, dbfId, name: `卡-${id}`, cost: 1, type: 'MINION', set, collectible: true };
}

test('arenaSetsSentinel: 未知新系列达到阈值才 degraded；已知旧系列不误报', () => {
  // 已知系列（含白名单外的旧狂野系列）不触发
  const known = [
    ...Array.from({ length: 135 }, (_, i) => collectible(`LOOT_${i}`, 1000 + i, 'LOOTAPALOOZA')),
    ...Array.from({ length: 30 }, (_, i) =>
      collectible(`EVH_${i}`, 3000 + i, 'ESCAPEFROM_VIOLET_HOLD'),
    ),
  ];
  assert.deepEqual(arenaSetsSentinel(known), { degraded: false, suspectSets: {} });

  // 阈值以下的未知系列（异常单卡/测试夹具噪声）不触发
  const fewUnknown = Array.from({ length: ARENA_SENTINEL_MIN_NEW_SET_CARDS - 1 }, (_, i) =>
    collectible(`NEW_${i}`, 5000 + i, 'NEXT_EXPANSION_37'),
  );
  assert.equal(arenaSetsSentinel(fewUnknown).degraded, false);

  // 达到阈值的未知系列 → degraded，并报出系列名与卡数
  const manyUnknown = Array.from({ length: ARENA_SENTINEL_MIN_NEW_SET_CARDS }, (_, i) =>
    collectible(`NEW_${i}`, 6000 + i, 'NEXT_EXPANSION_37'),
  );
  const hit = arenaSetsSentinel(manyUnknown);
  assert.equal(hit.degraded, true);
  assert.deepEqual(hit.suspectSets, { NEXT_EXPANSION_37: ARENA_SENTINEL_MIN_NEW_SET_CARDS });

  // 不可收藏卡与缺 set 卡不参与统计
  const uncollectible = Array.from({ length: 50 }, (_, i) => ({
    id: `TOK_${i}`,
    dbfId: 7000 + i,
    name: 't',
    cost: 0,
    set: 'NEXT_EXPANSION_37',
    collectible: false,
  }));
  assert.equal(arenaSetsSentinel(uncollectible).degraded, false);
});

test('CardsDb.arenaSetsStatus: 卡牌库加载后暴露哨兵结论', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([collectible('OK_1', 1, 'CORE')]);
  assert.deepEqual(db.arenaSetsStatus(), { degraded: false, suspectSets: {} });

  db.loadFromArray(
    Array.from({ length: ARENA_SENTINEL_MIN_NEW_SET_CARDS }, (_, i) =>
      collectible(`X_${i}`, 100 + i, 'BRAND_NEW_SET'),
    ),
  );
  const status = db.arenaSetsStatus();
  assert.equal(status.degraded, true);
  assert.deepEqual(Object.keys(status.suspectSets), ['BRAND_NEW_SET']);
});

test('哨兵基线：两份白名单全部包含在已知系列基线内（防维护时漏更新）', () => {
  for (const set of [...STANDARD_SETS, ...ARENA_SETS_36_0]) {
    assert.ok(
      KNOWN_COLLECTIBLE_SETS_2026_08.has(set),
      `白名单系列 ${set} 应同步维护进 KNOWN_COLLECTIBLE_SETS_2026_08`,
    );
  }
});

test('searchCollectible：职业浏览、费用/稀有过滤、英雄仅精确 id', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'CS2_029',
      dbfId: 315,
      name: 'Fireball',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      rarity: 'FREE',
      collectible: true,
    },
    {
      id: 'CS2_033',
      dbfId: 316,
      name: 'Water Elemental',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      rarity: 'RARE',
      collectible: true,
    },
    {
      id: 'CS2_200',
      dbfId: 317,
      name: 'Boulderfist Ogre',
      cost: 6,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      rarity: 'COMMON',
      collectible: true,
    },
    {
      id: 'EX1_279',
      dbfId: 318,
      name: 'Pyroblast',
      cost: 10,
      type: 'SPELL',
      cardClass: 'MAGE',
      rarity: 'EPIC',
      collectible: true,
    },
    {
      id: 'CS2_106',
      dbfId: 319,
      name: 'Fiery War Axe',
      cost: 3,
      type: 'WEAPON',
      cardClass: 'WARRIOR',
      rarity: 'COMMON',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: 'Jaina',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
  ]);
  assert.equal(
    db.searchCollectible('fi').some((c) => c.id === 'HERO_08'),
    false,
  );
  assert.equal(
    db.searchCollectible('HERO_08').some((c) => c.id === 'HERO_08'),
    true,
  );
  const mage = db
    .searchCollectible('', 80, { cardClass: 'MAGE' })
    .map((c) => c.id)
    .sort();
  assert.deepEqual(mage, ['CS2_029', 'CS2_033', 'CS2_200', 'EX1_279']);
  assert.deepEqual(
    db.searchCollectible('', 80, { cardClass: 'MAGE', type: 'SPELL', cost: '7+' }).map((c) => c.id),
    ['EX1_279'],
  );
  assert.deepEqual(
    db.searchCollectible('fire', 80, { cardClass: 'MAGE', rarity: 'COMMON' }).map((c) => c.id),
    ['CS2_029'],
  );
});

test('searchCollectible：有 classes 时只按 classes 判定，不因 cardClass=NEUTRAL 对任何职业放行', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'TTN_MULTI',
      dbfId: 4001,
      name: 'Multiclass Neutral',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      classes: ['MAGE', 'ROGUE'],
      collectible: true,
    },
    {
      id: 'CS2_200',
      dbfId: 317,
      name: 'Boulderfist Ogre',
      cost: 6,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ]);
  const mage = db
    .searchCollectible('', 80, { cardClass: 'MAGE' })
    .map((c) => c.id)
    .sort();
  const warrior = db
    .searchCollectible('', 80, { cardClass: 'WARRIOR' })
    .map((c) => c.id)
    .sort();
  assert.ok(mage.includes('TTN_MULTI'), 'classes 含 MAGE 时应出现在法师搜索');
  assert.ok(mage.includes('CS2_200'), '无 classes 的中立牌仍对法师放行');
  assert.equal(warrior.includes('TTN_MULTI'), false, 'classes 不含 WARRIOR 时不得因 NEUTRAL 放行');
  assert.ok(warrior.includes('CS2_200'), '无 classes 的中立牌仍对战士放行');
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
      premiumImage: undefined,
      dynamic: null,
    },
  );
});

test('CardsDb.load: 同 locale 在途去重，切语言中止旧下载（D-08）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-singleflight-'));
  const orig = globalThis.fetch;
  let calls = 0;
  const aborted: string[] = [];
  const pending = new Map<string, (response: Response) => void>();
  globalThis.fetch = ((input: string | URL | Request, init?: RequestInit) => {
    if (isBuildProbe(input)) return Promise.resolve(buildProbeResponse());
    calls++;
    const locale = String(input).includes('/zhCN/') ? 'zhCN' : 'enUS';
    return new Promise<Response>((resolve, reject) => {
      pending.set(locale, resolve);
      (init?.signal as AbortSignal | undefined)?.addEventListener('abort', () => {
        aborted.push(locale);
        reject(new DOMException('aborted', 'AbortError'));
      });
    });
  }) as typeof fetch;
  try {
    const db = new CardsDb(dir);
    const a = db.load('zhCN', true);
    const b = db.load('zhCN', true);
    assert.equal(calls, 1, '连点刷新只应发起一次 128 MB 上限的下载');
    pending.get('zhCN')!(new Response(JSON.stringify(RAW_ONE_CARD), { status: 200 }));
    await Promise.all([a, b]);
    assert.equal(calls, 1);

    // 快速切语言：旧下载被 abort，不再白读整份 body
    const zh = db.load('zhCN', true);
    const en = db.load('enUS', true);
    assert.equal(calls, 3);
    pending.get('enUS')!(
      new Response(JSON.stringify([{ id: 'EN_1', dbfId: 9, name: 'EN', cost: 1 }]), {
        status: 200,
      }),
    );
    await Promise.allSettled([zh, en]);
    assert.deepEqual(aborted, ['zhCN']);
    assert.equal(db.locale, 'enUS');
  } finally {
    globalThis.fetch = orig;
  }
});

test('CardsDb.download: maxBytes 收到实际量级（zhCN 实测约 40 MB）（D-08）', () => {
  const src = fs.readFileSync(path.resolve(__dirname, '../../../src/main/cards.ts'), 'utf8');
  assert.match(src, /CARDS_JSON_MAX_BYTES = 64 \* 1024 \* 1024/);
  assert.doesNotMatch(src, /maxBytes: 128 \* 1024 \* 1024/);
});

test('CardsDb: token 索引只对 token 命名约定建键（D-31）', () => {
  const db = cardsDb([
    { id: 'AAA_001', dbfId: 1, name: '母卡', cost: 3 },
    { id: 'AAA_001t', dbfId: 2, name: '衍生物', cost: 1, type: 'MINION' },
    { id: 'AAA_001t2', dbfId: 3, name: '衍生物2', cost: 1, type: 'MINION' },
    // 'Story_' / 'TB_BaconShop' 里的 t 后面跟长尾巴：不是 token 命名，不建键
    { id: 'Story_11_Arfus', dbfId: 4, name: '剧情卡', cost: 1, type: 'MINION' },
    { id: 'TB_BaconShop_HP_001', dbfId: 5, name: '战棋技能', cost: 0, type: 'MINION' },
  ]);
  const tokens = db.relatedGroupsOf('AAA_001').tokens.map((c) => c.id);
  assert.deepEqual(tokens.sort(), ['AAA_001t', 'AAA_001t2']);
  assert.deepEqual(db.relatedGroupsOf('S').tokens, [], '"Story_..." 的 t 不该建出 "S" 这种键');
  assert.deepEqual(db.relatedGroupsOf('TB_BaconShop_HP_001').tokens, []);
});

test('CardsDb: 卡池缓存有界，不随对局无限增长（C-24）', () => {
  const cards: CardData[] = [];
  for (let i = 0; i < 5; i++) {
    cards.push({
      id: `SEC_${i}`,
      dbfId: 100 + i,
      name: `奥秘${i}`,
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'EMERALD',
    });
  }
  const db = cardsDb(cards);
  const seen = new Set<CardData[]>();
  for (let i = 0; i < 200; i++) {
    seen.add(db.secretsOfClass(`MAGE${i}`, 'wild'));
    db.collectiblePool({ cost: i }, 'wild');
  }
  // 缓存被淘汰后重新计算：同一 key 的结果不再是同一对象引用（说明没有无限累积）
  const first = db.secretsOfClass('MAGE0', 'wild');
  assert.notEqual(first, [...seen][0]);
  assert.deepEqual(db.secretsOfClass('MAGE', 'wild'), db.secretsOfClass('MAGE', 'wild'));
});

test('CardsDb.searchCollectible: 预建索引不改变筛选语义（D-20）', () => {
  const db = cardsDb([
    {
      id: 'FIRE_1',
      dbfId: 1,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      rarity: 'FREE',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'MULTI_1',
      dbfId: 2,
      name: '多职业卡',
      cost: 8,
      type: 'MINION',
      rarity: 'RARE',
      cardClass: 'NEUTRAL',
      classes: ['MAGE', 'PRIEST'],
      collectible: true,
    },
    {
      id: 'HERO_1',
      dbfId: 3,
      name: '英雄',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    { id: 'NOCOL_1', dbfId: 4, name: '火球术仿制品', cost: 4, type: 'SPELL', collectible: false },
  ]);
  assert.deepEqual(
    db.searchCollectible('火球', 30).map((c) => c.id),
    ['FIRE_1'],
    '不可收藏卡不进索引',
  );
  assert.deepEqual(
    db.searchCollectible('', 30, { cardClass: 'PRIEST' }).map((c) => c.id),
    ['MULTI_1'],
    'classes 优先于 cardClass',
  );
  assert.deepEqual(
    db.searchCollectible('', 30, { cardClass: 'MAGE', rarity: 'COMMON' }).map((c) => c.id),
    ['FIRE_1'],
    'FREE 归入 COMMON 桶',
  );
  assert.deepEqual(
    db.searchCollectible('', 30, { cardClass: 'MAGE', cost: '7+' }).map((c) => c.id),
    ['MULTI_1'],
  );
  assert.deepEqual(
    db.searchCollectible('hero_1', 30).map((c) => c.id),
    ['HERO_1'],
    '英雄需精确 id',
  );
  assert.deepEqual(
    db
      .searchCollectible('', 30, { cardClass: 'MAGE' })
      .map((c) => c.id)
      .sort(),
    ['FIRE_1', 'MULTI_1'],
  );
});

test('CardsDb.load: 下载成功但写盘失败仍进内存并 ready，只记 persistError（D-03）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cards-persist-fail-'));
  const orig = globalThis.fetch;
  globalThis.fetch = jsonFetch(RAW_ONE_CARD);
  // 卡表落盘走异步原子写（D6），因此注入的是 fs.promises.rename；
  // 同步版一并拦住，避免将来路径改回同步时这条回归悄悄失效。
  const fsDefault = (await import('node:fs')).default as unknown as {
    renameSync: typeof fs.renameSync;
    promises: { rename: typeof fs.promises.rename };
  };
  const originalRename = fsDefault.renameSync;
  const originalRenameAsync = fsDefault.promises.rename;
  fsDefault.renameSync = ((from: fs.PathLike, to: fs.PathLike) => {
    if (String(to).includes('cards-zhCN-v6.json')) throw new Error('write denied');
    return originalRename(from, to);
  }) as typeof fs.renameSync;
  fsDefault.promises.rename = (async (from: fs.PathLike, to: fs.PathLike) => {
    if (String(to).includes('cards-zhCN-v6.json')) throw new Error('write denied');
    return originalRenameAsync(from, to);
  }) as typeof fs.promises.rename;
  try {
    const db = new CardsDb(dir);
    await db.load('zhCN', true);
    assert.equal(db.status, 'ready', '写盘失败不得让首启退化为 id 显示');
    assert.equal(db.error, undefined);
    assert.equal(db.get('AAA_001')?.name, RAW_ONE_CARD[0].name);
    assert.match(db.persistError ?? '', /write denied/);
    assert.equal(fs.existsSync(path.join(dir, 'cards-zhCN-v6.json')), false);
  } finally {
    fsDefault.renameSync = originalRename;
    fsDefault.promises.rename = originalRenameAsync;
    globalThis.fetch = orig;
  }
});
