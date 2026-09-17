/**
 * 2026-09-10 审阅台账「卡牌数据 / 云统计 / 日志追踪 / IPC」分区的回归用例：
 * P2-6 / P2-7 / P2-8 / P2-9 / P2-10 / P2-33 / P2-37（调用方）。
 * 单条缺陷的行为断言写在这里，源码锁只用于无法在 node 里驱动的 electron handler。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  CardsDb,
  firestonePackEntryCount,
  relatedDataEntryCount,
  snapshotRegression,
  SNAPSHOT_MIN_RATIO,
} from '../cards';
import { createAppContext } from '../mainContext';
import { CloudStatsService } from '../cloudStats';
import { ensureArenaClassStats, initMainCloud } from '../mainCloud';
import { runSettingsSideEffects } from '../mainIpcHandlers';
import { refreshFirestonePackFromInstall } from '../mainBoot/bootStores';
import type { FirestonePack } from '../firestonePack';

const REPO_ROOT = path.resolve(__dirname, '../../..');

function quietWarn<T>(fn: () => T): T {
  const warn = console.warn;
  console.warn = () => {};
  try {
    return fn();
  } finally {
    console.warn = warn;
  }
}

async function quietWarnAsync<T>(fn: () => Promise<T>): Promise<T> {
  const warn = console.warn;
  console.warn = () => {};
  try {
    return await fn();
  } finally {
    console.warn = warn;
  }
}

/* ---------- P2-6 / P2-8：劣化快照判据统一口径 ---------- */

test('snapshotRegression：数量骤减 / 空载荷判劣化；首次抓取与轻微波动放行（P2-6 / P2-8 共用口径）', () => {
  assert.equal(SNAPSHOT_MIN_RATIO, 0.6);
  assert.equal(snapshotRegression('x', 0, 0), 'x: empty payload (0 entries)');
  assert.equal(snapshotRegression('x', 0, 5000), 'x: empty payload (0 entries)');
  assert.equal(snapshotRegression('x', 12, 0), undefined, '首次抓取（旧快照为空）不设闸门');
  assert.equal(snapshotRegression('x', 6000, 5858), undefined, '增长放行');
  assert.equal(snapshotRegression('x', 5000, 5858), undefined, '轻微波动放行');
  const shrunk = snapshotRegression('related cards', 40, 5858);
  assert.ok(shrunk, '5858 → 40 必须判劣化');
  assert.match(shrunk!, /5858 -> 40/);
  // 判据是同一个函数：两处调用方各自只提供条目数口径
  assert.equal(relatedDataEntryCount({ children: { '1': [2] }, parents: { '2': 1 } }), 2);
  assert.equal(
    firestonePackEntryCount({ related: { A: ['B'], C: ['D'] }, groups: { DARK_GIFTS: ['E'] } }),
    3,
  );
  assert.equal(firestonePackEntryCount(null), 0);
});

test('P2-6 refreshRelated：官网截断分页（pageCount=1 只回首页）不得覆盖内存与磁盘快照', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-truncated-'));
  const current = path.join(dir, 'current.json');
  const saveTo = path.join(dir, 'saved.json');
  // 内置好快照：children 1..300、parents 1..300（共 600 条）
  const goodChildren: Record<string, number[]> = {};
  const goodParents: Record<string, number> = {};
  for (let i = 1; i <= 300; i++) {
    goodChildren[String(i)] = [i + 10_000];
    goodParents[String(i + 10_000)] = i;
  }
  fs.writeFileSync(current, JSON.stringify({ children: goodChildren, parents: goodParents }));
  fs.writeFileSync(saveTo, 'old-on-disk');
  const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
  db.loadRelated([current]);
  assert.equal(db.relatedEntryCount, 600, '前置：内存里是好快照');

  // 上游灰度：结构合法、抓取「正常结束」，但 pageCount 自报 1，只有 3 张卡
  const orig = globalThis.fetch;
  globalThis.fetch = (async () =>
    new Response(
      JSON.stringify({
        pageCount: 1,
        cards: [
          { id: 1, childIds: [10_001] },
          { id: 2, childIds: [10_002] },
          { id: 3, childIds: [10_003] },
        ],
      }),
      { status: 200 },
    )) as typeof fetch;
  try {
    const ok = await quietWarnAsync(() => db.refreshRelated(saveTo));
    assert.equal(ok, false, '劣化快照必须判失败');
    assert.equal(db.relatedEntryCount, 600, '内存必须保留好快照');
    assert.equal(fs.readFileSync(saveTo, 'utf8'), 'old-on-disk', '不得写盘（否则 mtime 永久胜出）');
    assert.ok(db.lastRelatedError);
    assert.match(db.lastRelatedError!.message, /collapsed 600 -> 3/);
    assert.match(db.lastRelatedError!.message, /pageCount=1/, '诊断里要带上游自报页数');
  } finally {
    globalThis.fetch = orig;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P2-8 refreshFirestonePackFromInstall：解包条目骤减不得写盘也不得热替换 ctx.firestonePack', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-firestone-shrink-'));
  const extractMod = require('../firestoneExtract') as {
    findLocalFirestone: unknown;
    extractFirestonePackFromInstallAsync: unknown;
  };
  const origFind = extractMod.findLocalFirestone;
  const origExtract = extractMod.extractFirestonePackFromInstallAsync;
  const goodRelated: Record<string, string[]> = {};
  for (let i = 0; i < 2089; i++) goodRelated[`CARD_${i}`] = [`TOKEN_${i}`];
  const good: FirestonePack = {
    version: '18.13.9',
    extractedAt: 1,
    related: goodRelated,
    groups: { DARK_GIFTS: ['G1'] },
  };
  try {
    const ctx = createAppContext();
    ctx.firestonePack = good;
    let loaded: FirestonePack | null = null;
    ctx.cardsDb = { loadFirestonePack: (p: FirestonePack) => (loaded = p) } as never;
    // 本机装了更高版本，但换了打包器 → 三组正则只捞到零星几条
    extractMod.findLocalFirestone = () => ({ version: '18.14.0', dir: '/tmp/fake' });
    extractMod.extractFirestonePackFromInstallAsync = async () => ({
      version: '18.14.0',
      extractedAt: 2,
      related: { CARD_0: ['TOKEN_0'], CARD_1: ['TOKEN_1'] },
      groups: {},
    });
    const updated = await quietWarnAsync(() =>
      refreshFirestonePackFromInstall(ctx, {
        userData: dir,
        appPath: dir,
        locale: 'zh-CN',
        resolveHsDir: () => '',
      }),
    );
    assert.equal(updated, false, '劣化解包不算「更新成功」');
    assert.equal(ctx.firestonePack, good, 'ctx 必须保留旧包');
    assert.equal(loaded, null, '不得热替换 cardsDb 的关系表');
    assert.equal(
      fs.existsSync(path.join(dir, 'cards', 'firestone-pack.json')),
      false,
      '不得写盘（写了就凭 18.14 > 18.13.9 永久胜出）',
    );
  } finally {
    extractMod.findLocalFirestone = origFind;
    extractMod.extractFirestonePackFromInstallAsync = origExtract;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

/* ---------- P2-10：refreshRelated single-flight ---------- */

function relatedFetchStub(counter: { pages: number }, release: Promise<void>): typeof fetch {
  return (async (input: unknown) => {
    counter.pages++;
    await release;
    const page = Number(/[?&]page=(\d+)/.exec(String(input))?.[1] ?? '1');
    return new Response(
      JSON.stringify({ pageCount: 1, cards: [{ id: page, childIds: [page + 1] }] }),
      { status: 200 },
    );
  }) as typeof fetch;
}

test('P2-10 refreshRelated：连点复用同一在途 promise，只跑一遍全量爬取', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-sf-'));
  const saveTo = path.join(dir, 'related-cards.json');
  const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
  const counter = { pages: 0 };
  let unblock = () => {};
  const gate = new Promise<void>((resolve) => (unblock = resolve));
  const orig = globalThis.fetch;
  globalThis.fetch = relatedFetchStub(counter, gate);
  try {
    const a = db.refreshRelated(saveTo);
    const b = db.refreshRelated(saveTo);
    const c = db.refreshRelated(saveTo);
    assert.equal(a, b, '在途必须复用同一个 promise 对象');
    assert.equal(a, c);
    assert.equal(db.relatedRefreshInFlight, true);
    unblock();
    assert.deepEqual(await Promise.all([a, b, c]), [true, true, true]);
    assert.equal(counter.pages, 1, '3 次连点只能产生 1 份分页爬取');
    assert.equal(db.relatedRefreshInFlight, false, '结束后必须清空在途标记');
  } finally {
    globalThis.fetch = orig;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P2-10 refreshRelated：失败后允许重试（在途标记不得粘住）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-related-sf-retry-'));
  const saveTo = path.join(dir, 'related-cards.json');
  const db = new CardsDb(dir, { downloadRetryBaseDelayMs: 1 });
  let attempts = 0;
  let failing = true;
  const orig = globalThis.fetch;
  globalThis.fetch = (async (input: unknown) => {
    attempts++;
    if (failing) throw new Error('network down');
    const page = Number(/[?&]page=(\d+)/.exec(String(input))?.[1] ?? '1');
    return new Response(
      JSON.stringify({ pageCount: 1, cards: [{ id: page, childIds: [page + 1] }] }),
      { status: 200 },
    );
  }) as typeof fetch;
  try {
    assert.equal(await db.refreshRelated(saveTo), false);
    assert.equal(db.relatedRefreshInFlight, false, '失败也要清空在途标记');
    const afterFail = attempts;
    failing = false;
    assert.equal(await db.refreshRelated(saveTo), true, '失败后必须允许重试');
    assert.ok(attempts > afterFail, '重试要真的再打一次网');
  } finally {
    globalThis.fetch = orig;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

/* ---------- P2-7：并发去重不得反噬代际提交 ---------- */

test('P2-7 getConstructedCardStats：并发去重不得抬代际，实例字段与复用方回调都要拿到 selection', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cloud-gen-'));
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
  let release = () => {};
  const gate = new Promise<void>((resolve) => (release = resolve));
  let overviewHits = 0;
  const svc = new CloudStatsService(dir, {
    enabled: true,
    fetchFn: async (url: string) => {
      if (url.includes('overview-from-hourly')) {
        overviewHits++;
        // 第二次调用在这段等待里加入，命中在途去重
        await gate;
        return new Response(JSON.stringify(overview), { status: 200 });
      }
      const id = Number(/\/archetype\/(\d+)\.gz\.json$/.exec(url)?.[1] ?? 0);
      if (id === 2) {
        return new Response(
          JSON.stringify({ cardsData: ['A', 'B', 'C', 'D', 'E'].map((c) => row(c, 80)) }),
          { status: 200 },
        );
      }
      return new Response(JSON.stringify({ cardsData: [row(`OTHER_${id}_1`, 20)] }), {
        status: 200,
      });
    },
  });
  try {
    const preferred = ['CORE_A', 'B', 'C', 'D', 'E'];
    const firstSel: unknown[] = [];
    const secondSel: unknown[] = [];
    const a = svc.getConstructedCardStats(preferred, (sel) => firstSel.push(sel));
    const b = svc.getConstructedCardStats(preferred, (sel) => secondSel.push(sel));
    release();
    const [ra, rb] = await Promise.all([a, b]);
    assert.equal(ra, rb, '同参数在途调用共用一次拉取');
    assert.equal(overviewHits, 1);
    // 实例字段：被去重的第二次调用不得把代际抬到 N+1 让正在跑的那轮 current() 恒 false
    assert.deepEqual(
      svc.constructedSelection,
      { aggregate: false, archetypeId: 2, archetypeName: 'matched-deck', matchedCards: 5 },
      'constructedSelection 不得停在 undefined',
    );
    assert.notEqual(svc.constructedUpdatedAt, undefined, '构筑抓取时间不得整轮为 undefined');
    // mainCloud 靠回调取值再写 ctx：复用方也必须收到 selection
    assert.ok(
      secondSel.some((sel) => sel !== undefined),
      '被去重的调用方只收到 undefined 就会把 cloudConstructedSelection 写空',
    );
    assert.ok(firstSel.some((sel) => sel !== undefined));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

/* ---------- P2-9：竞技场职业云表半成功后另一模式仍可重试 ---------- */

function cloudStatsStub(hit: { normal: number; ug: number }, ugOk: () => boolean) {
  return {
    currentSlice: () => ({ arenaTimeSlice: 'last-patch' }),
    arenaCardStats: async (mode: string) => {
      if (mode === 'arena') {
        hit.normal++;
        return new Map([['AAA_001', { winrate: 55 }]]);
      }
      hit.ug++;
      return ugOk() ? new Map([['AAA_001', { winrate: 44 }]]) : null;
    },
  };
}

test('P2-9 ensureArenaClassStats：普通模式成功、地下 404 后，地下仍能在同一 TTL 周期内重试', async () => {
  const ctx = createAppContext();
  ctx.settings = { all: { cloudStatsEnabled: true } } as never;
  const hit = { normal: 0, ug: 0 };
  let ugOk = false;
  ctx.cloudStats = cloudStatsStub(hit, () => ugOk) as never;
  initMainCloud({ ctx, broadcast: () => {}, bundledDataFiles: () => [] });

  await ensureArenaClassStats('MAGE');
  assert.equal(ctx.cloudArenaClassNormal.has('mage'), true, '前置：普通模式已有数据');
  assert.equal(ctx.cloudArenaClassUg.has('mage'), false, '前置：地下模式 404');
  assert.deepEqual(hit, { normal: 1, ug: 1 });

  ugOk = true;
  await ensureArenaClassStats('MAGE');
  assert.equal(ctx.cloudArenaClassUg.has('mage'), true, '地下模式必须能单独补拉，而不是被永久阻塞');
  assert.equal(hit.normal, 1, '已有数据的普通模式不得重复打网');
  assert.equal(hit.ug, 2);

  await ensureArenaClassStats('MAGE');
  assert.deepEqual(hit, { normal: 1, ug: 2 }, '两个模式都齐了才整体跳过');
});

/* ---------- P2-33：设置副作用隔离 ---------- */

test('P2-33 runSettingsSideEffects：单步抛错不阻断后续同步，返回失败步骤名', () => {
  const ran: string[] = [];
  const failed = quietWarn(() =>
    runSettingsSideEffects([
      ['syncTray', () => ran.push('syncTray')],
      [
        'syncExtraWindows',
        () => {
          ran.push('syncExtraWindows');
          throw new Error('createExtraPanelWindow failed');
        },
      ],
      ['syncObsClient', () => ran.push('syncObsClient')],
      ['syncTwitchBot', () => ran.push('syncTwitchBot')],
      ['syncHttpOverlay', () => ran.push('syncHttpOverlay')],
      ['syncCloudStats', () => ran.push('syncCloudStats')],
      ['syncMemoryReader', () => ran.push('syncMemoryReader')],
      ['broadcast', () => ran.push('broadcast')],
    ]),
  );
  assert.deepEqual(failed, ['syncExtraWindows']);
  assert.deepEqual(ran, [
    'syncTray',
    'syncExtraWindows',
    'syncObsClient',
    'syncTwitchBot',
    'syncHttpOverlay',
    'syncCloudStats',
    'syncMemoryReader',
    'broadcast',
  ]);
});

test('P2-33 set-setting：settings.set 失败才回 ipcWrite，副作用走隔离执行器（源码锁）', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'mainIpcHandlers.ts'), 'utf8');
  const start = src.indexOf("handleIpc('set-setting'");
  const next = src.indexOf("handleIpc('", start + 20);
  const handler = src.slice(start, next > 0 ? next : start + 8000);
  // ipcWrite 只能出现在包着 settings.set 的那一段 catch 里
  assert.equal(
    (handler.match(/return ipcWrite\(\)/g) ?? []).length,
    1,
    'set-setting 只允许一处 ipcWrite（settings.set 自身失败）',
  );
  assert.match(
    handler,
    /host\.ctx\.settings\.set\(patch\);[\s\S]{0,120}\}[\s\S]{0,120}catch[\s\S]{0,200}return ipcWrite\(\)/,
  );
  // 副作用不得再与 settings.set 共用一个 try；失败步骤经 ipcOkApplied 回传
  assert.match(handler, /return ipcOkApplied\(runSettingsSideEffects\(steps\)\);/);
  assert.match(handler, /steps\.push\(\['applyLanguage'/);
  for (const name of [
    'syncTray',
    'syncExtraWindows',
    'syncObsClient',
    'syncTwitchBot',
    'syncHttpOverlay',
    'syncCloudStats',
    'syncMemoryReader',
  ]) {
    assert.match(handler, new RegExp(`steps\\.push\\(\\['${name}'`), `${name} 未进隔离执行器`);
  }
});

/* ---------- P2-37：零样本结果不得当概率下发（IPC 调用方） ---------- */

test('P2-37 simulate-bg-battle：noData 摘要回 null，不把 0/0/0 当概率下发（源码锁）', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'mainIpcHandlers.ts'), 'utf8');
  const handler = src.slice(src.indexOf("handleIpc('simulate-bg-battle'"));
  assert.match(handler.slice(0, 1200), /'noData' in reply[\s\S]{0,80}return null/);
});
