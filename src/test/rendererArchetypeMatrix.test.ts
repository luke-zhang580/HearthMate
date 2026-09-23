/**
 * WP-4A：战绩页「原型对阵」矩阵与应用内刷新原型库（happy-dom，真 index.html + 真模块）。
 *
 * 锁住：
 *   · 矩阵按宿主给的行列画出来，未识别行在最后、样本少的格叠 ○、原型库来源如实写出（D-11）；
 *   · 刷新按钮挂在云统计开关下（关着置灰、不发请求）；
 *   · 刷新先出草稿报告，**用户点「确认写入」之前不发 apply**（PR-01：确认后才落盘）；
 *   · 「恢复原型库」只在当前库是应用内刷新生成时出现。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { flush } from './fixtures/entry';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: Record<string, unknown>): void;
}
interface MatrixModule {
  refreshArchetypeMatrix(): Promise<void>;
  renderArchetypeMatrix(): void;
  bindArchetypeMatrix(): void;
  MATRIX_SAMPLE_MIN: number;
}

/** 文案取键名本身：断言只认「用的是哪个键」，不被译文改动带红 */
const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

const bucket = (w: number, l: number): Record<string, number> => ({
  w,
  l,
  tied: 0,
  total: w + l,
});

const MATRIX = {
  decks: [
    { key: 'fp-a', name: '我的法', klass: 'MAGE', games: 9 },
    { key: '*', games: 2, other: true },
  ],
  rows: [
    {
      id: 'druid-attack',
      name: '攻击德',
      klass: 'DRUID',
      total: bucket(5, 3),
      cells: [bucket(5, 2), bucket(0, 1)],
      backfilled: 2,
      ambiguous: 0,
    },
    {
      id: '',
      name: '',
      total: bucket(1, 2),
      cells: [bucket(1, 1), bucket(0, 1)],
      backfilled: 0,
      ambiguous: 0,
    },
  ],
  total: 11,
  identified: 8,
  backfilled: 2,
  scope: 'active',
  library: { origin: 'refreshed', count: 30, patch: '36.6' },
};

const REPORT = {
  ok: true,
  draftId: '0123abcd0123abcd',
  generatedAt: 1,
  source: 'Firestone',
  slice: { format: 'standard', rank: 'legend-diamond', time: 'last-patch' },
  basePatch: '36.6',
  upstreamPatch: '36.8',
  localCount: 28,
  cloudCount: 24,
  report: {
    likelyStale: [{ id: 'mage-old', nameEn: 'Old Mage' }],
    missingLocally: [],
    unknownCoreCards: [],
  },
  additions: [
    {
      id: 'face-hunter-cloud2',
      cloudId: 2,
      klass: 'HUNTER',
      name: 'Face Hunter',
      coreCards: [{ id: 'H1', name: '猎1', perGame: 1.8 }],
      totalGames: 800,
    },
  ],
  skipped: [{ cloudId: 3, name: 'mixed', totalGames: 10, reason: 'class' }],
  detailFailures: [],
};

type Calls = { method: string; args: unknown[] }[];

test('原型对阵矩阵：行列、未识别、样本标记、来源；刷新按草稿 → 确认 → 写入走，关云统计即置灰', async () => {
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    let cloudOn = false;
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: I18N,
      settings: { streamerMode: false, cloudStatsEnabled: cloudOn },
      hs: {},
      game: {},
    }));
    const calls: Calls = [];
    const state = await importRenderer<StateModule>('appMatches/state.js');
    state.setHost({
      $: (sel: string) => document.querySelector(sel),
      api: {
        getArchetypeMatrix: (...args: unknown[]) => {
          calls.push({ method: 'getArchetypeMatrix', args });
          return Promise.resolve(MATRIX);
        },
        refreshArchetypes: (...args: unknown[]) => {
          calls.push({ method: 'refreshArchetypes', args });
          const action = (args[0] as { action: string }).action;
          return Promise.resolve(action === 'draft' ? REPORT : { ok: true, added: 1, count: 29 });
        },
      },
      syncActionButtons: () => {},
      reconcileMainCardPop: () => {},
      renderDeckLibIfLoaded: () => {},
      scheduleRender: () => {},
    });
    const mod = await importRenderer<MatrixModule>('appMatches/archetypeMatrix.js');
    mod.bindArchetypeMatrix();

    /* ① 云统计关着：刷新按钮置灰并说明原因（不会发请求） */
    const refresh = document.querySelector('#btn-archetypes-refresh') as unknown as HTMLElement & {
      disabled: boolean;
    };
    assert.equal(refresh.disabled, true, '云统计关着时刷新按钮应置灰');
    assert.equal(refresh.getAttribute('data-tip'), 'matrix.refreshNeedsCloud');

    /* ② 矩阵：请求带上战绩页的筛选与范围；两行两列 + 合计 */
    await mod.refreshArchetypeMatrix();
    const req = calls.find((c) => c.method === 'getArchetypeMatrix')?.args[0] as Record<
      string,
      unknown
    >;
    assert.ok(req && 'includeArchived' in req && 'oppClass' in req, '入参同战绩摘要');
    const heads = [...document.querySelectorAll('#matrix-head th')].map((th) => th.textContent);
    assert.deepEqual(heads, [
      'matrix.colArchetype',
      '我的法',
      'matrix.otherDecks',
      'matrix.colTotal',
    ]);
    const rows = [...document.querySelectorAll('#matrix-body tr')] as unknown as HTMLElement[];
    assert.equal(rows.length, 2);
    assert.ok((rows[0]!.textContent ?? '').startsWith('攻击德'));
    assert.ok(rows[1]!.classList.contains('matrix-unknown'), '未识别行在最后');
    assert.ok((rows[1]!.textContent ?? '').startsWith('matrix.unknownRow'));
    const firstCells = [...rows[0]!.querySelectorAll('td')] as unknown as HTMLElement[];
    assert.ok((firstCells[1]!.textContent ?? '').startsWith('5-2'), '格里是 W-L');
    assert.ok(firstCells[1]!.querySelector('.matrix-rate'), '有胜率');
    assert.ok(!firstCells[1]!.querySelector('.shape.sample'), '7 局不叠样本标记');
    assert.ok(firstCells[2]!.querySelector('.shape.sample'), '1 局叠 ○ 样本标记');
    assert.ok(
      (firstCells[0]!.getAttribute('data-tip') ?? '').includes('matrix.rowBackfilled'),
      '回填局数写进提示',
    );
    assert.equal(document.querySelector('#matrix-source')?.textContent, 'matrix.library.refreshed');
    assert.equal(document.querySelector('#matrix-summary')?.textContent, 'matrix.summary');
    const table = document.querySelector('#matrix-table') as unknown as HTMLElement;
    assert.ok(!table.classList.contains('hidden'));
    const revert = document.querySelector('#btn-archetypes-revert') as unknown as HTMLElement;
    assert.ok(!revert.classList.contains('hidden'), '当前库是应用内刷新生成的：出「恢复原型库」');

    /* ③ 开云统计 → 刷新：先出草稿报告，确认前不发 apply */
    cloudOn = true;
    mod.renderArchetypeMatrix();
    assert.equal(refresh.disabled, false);
    refresh.click();
    await flush();
    assert.deepEqual(
      calls.filter((c) => c.method === 'refreshArchetypes').map((c) => c.args[0]),
      [{ action: 'draft' }],
      '点刷新只生成草稿',
    );
    const dialog = document.querySelector('#hm-info') as unknown as HTMLElement & { open: boolean };
    assert.equal(dialog.open, true, '草稿报告要给用户看');
    assert.equal(document.querySelector('#hm-info-title')?.textContent, 'matrix.draft.title');
    const body = document.querySelector('#hm-info-body')?.textContent ?? '';
    for (const key of [
      'matrix.draft.source',
      'matrix.draft.summary',
      'matrix.draft.added',
      'matrix.draft.stale',
      'matrix.draft.skipped',
    ]) {
      assert.ok(body.includes(key), `报告缺 ${key}：${body}`);
    }
    const apply = document.querySelector(
      '#hm-info-actions [data-info-action="matrix.draft.apply"]',
    ) as unknown as HTMLElement;
    assert.ok(apply, '报告里要有「确认写入」');
    apply.click();
    await flush();
    const refreshCalls = calls
      .filter((c) => c.method === 'refreshArchetypes')
      .map((c) => c.args[0]);
    assert.deepEqual(refreshCalls, [
      { action: 'draft' },
      { action: 'apply', draftId: REPORT.draftId },
    ]);
    assert.equal(dialog.open, false);
  });
});
