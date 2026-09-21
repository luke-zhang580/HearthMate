/**
 * 战绩页「含归档」范围开关（D4）。
 *
 * 主进程侧早就支持按范围取数（stats.page / summary / allRecords 的 includeArchived），
 * 但战绩页一直没有开关，归档局只能靠 CSV 全量导出去看。这里锁住新行为：
 *   · 勾选后分页 / 摘要 / CSV 三条路径都带 includeArchived: true；
 *   · 未勾选时主进程顺带回报的归档局数要上屏（筛选栏「含归档」旁）；
 *   · 范围进 matchFilterKey——否则两种范围的在途去重与摘要缓存会互相串味。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Event } from 'happy-dom';
import type { HTMLInputElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface MatchesModule {
  initAppMatches(host: Record<string, unknown>): void;
  maybeRefetchMatches(force?: boolean): Promise<void>;
  bindMatchesEvents(): void;
  syncArchivedScopeLabel(): void;
  renderMatches(): void;
}

interface FiltersModule {
  includeArchivedSelected(): boolean;
  matchFilterKey(): string;
  refreshMatchSummary(): Promise<void>;
}

interface StateModule {
  st: Record<string, unknown> & { matchesArchived: number | null };
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

interface Calls {
  page: Record<string, unknown>[];
  summary: Record<string, unknown>[];
  csv: Record<string, unknown>[];
}

async function setup(
  doc: Doc,
  page: { records: unknown[]; total: number; archived?: number },
): Promise<{
  matches: MatchesModule;
  filters: FiltersModule;
  state: StateModule;
  calls: Calls;
}> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    lang: 'zh-CN',
    i18n: I18N,
    settings: { streamerMode: false },
    hs: {},
    game: {},
  }));
  const state = await importRenderer<StateModule>('appMatches/state.js');
  const filters = await importRenderer<FiltersModule>('appMatches/filters.js');
  const matches = await importRenderer<MatchesModule>('appMatches.js');
  const calls: Calls = { page: [], summary: [], csv: [] };
  matches.initAppMatches({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      getMatchPage: (q: Record<string, unknown>) => {
        calls.page.push(q);
        return Promise.resolve(page);
      },
      getMatchSummary: (q: Record<string, unknown>) => {
        calls.summary.push(q);
        return Promise.resolve(null);
      },
      exportMatchesCsv: (o: Record<string, unknown>) => {
        calls.csv.push(o);
        return Promise.resolve({ ok: true, path: '/tmp/a.csv' });
      },
    },
    syncActionButtons: () => {},
    reconcileMainCardPop: () => {},
    renderDeckLibIfLoaded: () => {},
    scheduleRender: () => {},
  });
  Object.assign(state.st, {
    matchesCache: [],
    matchesTotal: 0,
    matchesArchived: null,
    matchesRev: 0,
    matchesKey: '',
    matchesLoaded: false,
    matchesInFlightKey: null,
    matchesSummary: null,
    matchesSummaryKey: '',
    matchesSummaryInFlightKey: null,
    lastMatchesFp: '',
    lastMatchesBaseFp: '',
  });
  return { matches, filters, state, calls };
}

test('默认不勾：分页与摘要都要 includeArchived: false，归档局数上屏', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { matches, filters, state, calls } = await setup(doc, {
      records: [],
      total: 3,
      archived: 7,
    });
    assert.equal(filters.includeArchivedSelected(), false, '范围开关默认必须是关的');
    assert.equal(
      byId<HTMLInputElement>('matches-preserve-real-names').checked,
      false,
      '保留真实名称必须默认关闭',
    );

    await matches.maybeRefetchMatches(true);
    await filters.refreshMatchSummary();

    assert.equal(calls.page.at(-1)!.includeArchived, false);
    assert.equal(calls.summary.at(-1)!.includeArchived, false);
    assert.equal(state.st.matchesArchived, 7, '主进程顺带回报的归档局数没收下');

    matches.syncArchivedScopeLabel();
    assert.ok(byId('matches-archived-count').textContent, '归档局数没上屏');
  });
});

test('勾上「含归档」：分页 / 摘要 / CSV 三条路径一并换范围', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { matches, filters, calls } = await setup(doc, { records: [], total: 10 });
    const box = byId<HTMLInputElement>('match-filter-archived');
    box.checked = true;
    byId<HTMLInputElement>('matches-preserve-real-names').checked = true;
    assert.equal(filters.includeArchivedSelected(), true);

    await matches.maybeRefetchMatches(true);
    await filters.refreshMatchSummary();
    assert.equal(calls.page.at(-1)!.includeArchived, true, '分页没进归档，翻不到更早的局');
    assert.equal(calls.summary.at(-1)!.includeArchived, true);

    matches.bindMatchesEvents();
    byId('btn-export-csv').dispatchEvent(new Event('click', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(calls.csv.at(-1)!.includeArchived, true, 'CSV 没跟着页面范围走');
    assert.equal(calls.csv.at(-1)!.preserveRealNames, true, '显式保留名称没有送到主进程');
  });
});

test('范围进 matchFilterKey：两种范围不得共用同一个去重键', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { filters } = await setup(doc, { records: [], total: 0 });
    const active = filters.matchFilterKey();
    byId<HTMLInputElement>('match-filter-archived').checked = true;
    const all = filters.matchFilterKey();
    assert.notEqual(active, all, '范围不进键，切换范围时在途请求会被当成同一个而丢掉');
  });
});

test('切换范围走与筛选变更同一条路：清缓存并重新拉取', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { matches, state, calls } = await setup(doc, { records: [], total: 0, archived: 2 });
    await matches.maybeRefetchMatches(true);
    const before = calls.page.length;
    state.st.matchesCache = [{ ts: 1 }];

    matches.bindMatchesEvents();
    const box = byId<HTMLInputElement>('match-filter-archived');
    box.checked = true;
    box.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 0));

    assert.ok(calls.page.length > before, '切换范围没有重新拉取');
    assert.equal(calls.page.at(-1)!.includeArchived, true);
  });
});
