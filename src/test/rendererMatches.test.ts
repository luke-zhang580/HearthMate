/**
 * 战绩表的局部渲染（docs/12 §3 U5）。
 *
 * 旧写法：任一行展开 / 折叠、任一次「加载更早」都 `body.innerHTML=''` 重建整表——
 * 累计到 2000 级时一次点击要重建上万个节点。这里锁住新行为：
 *   · 展开 / 折叠只插拔那一行的明细行，其余 `tr` 必须还是**同一批 DOM 节点**；
 *   · 「加载更早」只在末尾追加，已画好的行同样保持节点同一性；
 *   · 前缀对不上（不是纯追加）时必须老实退回整表重建，不能错位。
 * 节点同一性是这条的核心断言：只比行数会被「重建出一模一样的表」蒙混过去。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { KeyboardEvent, MouseEvent } from 'happy-dom';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface MatchesModule {
  initAppMatches(host: Record<string, unknown>): void;
  renderMatches(): void;
}

interface StateModule {
  st: {
    matchesCache: unknown[];
    matchesTotal: number;
    matchesDisplayLimit: number;
    matchesRev: number;
    matchesSummary: unknown;
    matchesSummaryKey: string;
    expandedMatchKeys: Set<string>;
    lastMatchesFp: string;
    lastMatchesBaseFp: string;
    matchReplayStep: Map<string, number>;
  };
  hooks: { renderMatches(): void; growMatches(): void };
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

/** n 条互不相同的对局，时间升序（与 matchesCache 的口径一致） */
function fakeMatches(n: number): Record<string, unknown>[] {
  return Array.from({ length: n }, (_v, i) => ({
    ts: Date.UTC(2026, 0, 1) + i * 60_000,
    sourceKey: `k-${i}`,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    myClass: 'MAGE',
    oppClass: 'DRUID',
    oppName: `对手${i}`,
    result: i % 2 ? 'WON' : 'LOST',
    turns: 10 + i,
    durationSec: 300,
    myPlayed: [],
    oppPlayed: [],
  }));
}

async function setupMatches(
  doc: Doc,
  cache: Record<string, unknown>[],
  displayLimit: number,
): Promise<{ matches: MatchesModule; state: StateModule; renders: number[] }> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    lang: 'zh-CN',
    i18n: I18N,
    settings: { streamerMode: false },
    hs: {},
    game: {},
  }));
  const state = await importRenderer<StateModule>('appMatches/state.js');
  const matches = await importRenderer<MatchesModule>('appMatches.js');
  const renders: number[] = [];
  matches.initAppMatches({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      getMatchSummary: () => new Promise(() => {}),
      getMatchPage: () => new Promise(() => {}),
      setMatchNote: () => Promise.resolve(true),
    },
    syncActionButtons: () => {},
    reconcileMainCardPop: () => renders.push(1),
    renderDeckLibIfLoaded: () => {},
    scheduleRender: () => {},
  });
  Object.assign(state.st, {
    matchesCache: cache,
    matchesTotal: cache.length,
    matchesDisplayLimit: displayLimit,
    matchesRev: 0,
    matchesSummary: null,
    matchesSummaryKey: '',
    lastMatchesFp: '',
    lastMatchesBaseFp: '',
  });
  state.st.expandedMatchKeys.clear();
  state.st.matchReplayStep.clear();
  return { matches, state, renders };
}

const rowsOf = (doc: Doc): HTMLElement[] =>
  [...doc.querySelectorAll('#matches-body tr.match-row')] as HTMLElement[];
const detailsOf = (doc: Doc): HTMLElement[] =>
  [...doc.querySelectorAll('#matches-body tr.match-detail-row')] as HTMLElement[];
const click = (el: HTMLElement): void => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
};

test('展开 / 折叠只插拔那一行的明细行，其余行保持同一批 DOM 节点', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { matches, state } = await setupMatches(doc, fakeMatches(5), 20);
    matches.renderMatches();
    const before = rowsOf(doc);
    assert.equal(before.length, 5);
    assert.equal(detailsOf(doc).length, 0);

    // 第 2 行展开（表体按新→旧排，索引与 cache 相反，这里只认节点）
    const target = before[1]!;
    const key = target.dataset.matchKey!;
    click(target);

    const after = rowsOf(doc);
    assert.equal(after.length, 5, '行数不变');
    for (let i = 0; i < before.length; i++) {
      assert.equal(after[i], before[i], `第 ${i} 行被重建了——这正是 U5 要消除的整表重建`);
    }
    const details = detailsOf(doc);
    assert.equal(details.length, 1);
    assert.equal(details[0]!.dataset.matchKey, key, '明细行挂在被点的那一行上');
    assert.equal(target.nextElementSibling, details[0], '明细行紧跟在它自己的行后面');
    assert.equal(target.getAttribute('aria-expanded'), 'true');
    assert.ok(state.st.expandedMatchKeys.has(key));

    click(target);
    assert.equal(detailsOf(doc).length, 0, '折叠即摘掉明细行');
    assert.equal(target.getAttribute('aria-expanded'), 'false');
    assert.equal(state.st.expandedMatchKeys.has(key), false);
    const after2 = rowsOf(doc);
    for (let i = 0; i < before.length; i++) assert.equal(after2[i], before[i]);
  });
});

test('展开 / 折叠后指纹已补齐：紧接着的 renderMatches 不再重建整表', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { matches } = await setupMatches(doc, fakeMatches(4), 20);
    matches.renderMatches();
    const before = rowsOf(doc);
    click(before[0]!);
    matches.renderMatches();
    const after = rowsOf(doc);
    assert.equal(after.length, before.length);
    for (let i = 0; i < before.length; i++) {
      assert.equal(after[i], before[i], '局部更新后指纹没补齐，下一帧又整表重画了');
    }
    assert.equal(detailsOf(doc).length, 1, '明细行也没被重建掉');
  });
});

test('多行同时展开：每行各挂各的明细行，互不影响', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { matches } = await setupMatches(doc, fakeMatches(4), 20);
    matches.renderMatches();
    const rows = rowsOf(doc);
    click(rows[0]!);
    click(rows[2]!);
    assert.deepEqual(
      detailsOf(doc).map((d) => d.dataset.matchKey),
      [rows[0]!.dataset.matchKey, rows[2]!.dataset.matchKey],
    );
    click(rows[0]!);
    assert.deepEqual(
      detailsOf(doc).map((d) => d.dataset.matchKey),
      [rows[2]!.dataset.matchKey],
      '折叠一行不得连累另一行',
    );
  });
});

test('「加载更早」只在末尾追加，已画好的行不重建', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const cache = fakeMatches(10);
    const { matches, state } = await setupMatches(doc, cache, 4);
    matches.renderMatches();
    const before = rowsOf(doc);
    assert.equal(before.length, 4);

    // 放宽显示上限后走增量渲染（paging.ts 点「加载更早」的本地分支就是这两步）
    state.st.matchesDisplayLimit = 8;
    state.st.matchesRev++;
    state.hooks.growMatches();

    const after = rowsOf(doc);
    assert.equal(after.length, 8);
    for (let i = 0; i < before.length; i++) {
      assert.equal(after[i], before[i], `第 ${i} 行被重建了——「加载更早」不该整表重画`);
    }
    // 追加的行必须接着上一段的记录，不能重复也不能跳号
    assert.equal(new Set(after.map((tr) => tr.dataset.matchKey)).size, 8, '追加出了重复行');
  });
});

test('「加载更早」时已展开的行：明细行跟着保留，新段落也能立刻展开', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { matches, state } = await setupMatches(doc, fakeMatches(10), 4);
    matches.renderMatches();
    const before = rowsOf(doc);
    click(before[1]!);
    const detail = detailsOf(doc)[0]!;

    state.st.matchesDisplayLimit = 8;
    state.st.matchesRev++;
    state.hooks.growMatches();

    assert.equal(detailsOf(doc)[0], detail, '已展开行的明细行被重建了');
    const after = rowsOf(doc);
    click(after[6]!);
    assert.equal(detailsOf(doc).length, 2);
    assert.equal(
      (after[6]!.nextElementSibling as HTMLElement).dataset.matchKey,
      after[6]!.dataset.matchKey,
    );
  });
});

test('前缀对不上（不是纯追加）时退回整表重建，不错位', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const cache = fakeMatches(6);
    const { matches, state } = await setupMatches(doc, cache, 6);
    matches.renderMatches();
    const before = rowsOf(doc);
    assert.equal(before.length, 6);

    // 最新一局被移走（例如清除战绩后重新拉取），新列表的前缀与已渲染的对不上
    state.st.matchesCache = cache.slice(0, 5);
    state.st.matchesTotal = 5;
    state.st.matchesRev++;
    state.hooks.growMatches();

    const after = rowsOf(doc);
    assert.equal(after.length, 5);
    assert.notEqual(after[0], before[0], '前缀变了必须重建，不能拿旧节点顶着');
    assert.equal(new Set(after.map((tr) => tr.dataset.matchKey)).size, 5, '重建后仍有重复行');
  });
});

test('战绩行保持表格行语义：不挂 role=button，可展开性走 aria-expanded，Enter 可展开（UI-17）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { matches } = await setupMatches(doc, fakeMatches(3), 20);
    matches.renderMatches();
    const rows = rowsOf(doc);
    assert.equal(rows.length, 3);
    for (const r of rows) {
      assert.equal(r.getAttribute('role'), null, 'role=button 会把整行从表格语义里摘掉');
      assert.equal(r.getAttribute('aria-expanded'), 'false');
      assert.equal(r.tabIndex, 0, '行仍要能被 Tab 到');
      assert.ok(r.querySelectorAll('td').length > 3, '单元格还在');
    }
    rows[0]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    assert.equal(rows[0]!.getAttribute('aria-expanded'), 'true');
  });
});

test('D1-17：「加载更早」翻出的旧记录与展开行在 matchesRevision 刷新后保留；总数变少（清除 / 归档）才整换', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const all = fakeMatches(401);
    let reply: { records: unknown[]; total: number } = { records: all.slice(200, 400), total: 400 };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: I18N,
      settings: { streamerMode: false },
      hs: {},
      game: {},
      matchesRevision: 1,
    }));
    const state = await importRenderer<StateModule>('appMatches/state.js');
    const matches = (await importRenderer<MatchesModule>('appMatches.js')) as MatchesModule & {
      maybeRefetchMatches(force?: boolean): Promise<void>;
    };
    matches.initAppMatches({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        getMatchSummary: () => new Promise(() => {}),
        getMatchPage: () => Promise.resolve(reply),
        setMatchNote: () => Promise.resolve(true),
      },
      syncActionButtons: () => {},
      reconcileMainCardPop: () => {},
      renderDeckLibIfLoaded: () => {},
      scheduleRender: () => {},
    });
    const st = state.st as StateModule['st'] & { matchesLoaded: boolean; matchesKey: string };
    Object.assign(st, { matchesLoaded: false, matchesKey: '', matchesCache: [], matchesRev: 0 });
    st.expandedMatchKeys.clear();
    await matches.maybeRefetchMatches(true);
    assert.equal(st.matchesCache.length, 200, '用例前提：首页 200 条');
    // 用户点「加载更早」翻到第 2 页，并展开了一局旧的
    st.matchesCache = [...all.slice(0, 200), ...st.matchesCache];
    st.matchesDisplayLimit = 400;
    st.expandedMatchKeys.add('k-5');

    // 一局结束落库 → matchesRevision 抬版本 → force 刷新拿到最新 200 条（含新的一局）
    reply = { records: all.slice(201, 401), total: 401 };
    await matches.maybeRefetchMatches(true);
    const keys = (st.matchesCache as { sourceKey: string }[]).map((r) => r.sourceKey);
    assert.equal(keys.length, 401, '翻出来的旧记录被清回第一页');
    assert.equal(keys[0], 'k-0');
    assert.equal(keys.at(-1), 'k-400');
    assert.equal(new Set(keys).size, 401, '合并要按键去重');
    assert.ok(st.matchesDisplayLimit >= 400, '显示上限被复位成 200');
    assert.ok(st.expandedMatchKeys.has('k-5'), '正在看的展开行不该消失');

    // 清除战绩：总数变少 → 整换，不得残留已删记录
    reply = { records: [], total: 0 };
    await matches.maybeRefetchMatches(true);
    assert.equal(st.matchesCache.length, 0);
  });
});

test('IR-H2-04：战棋局的「我方」列写英雄名，不再是「未知」职业', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const cache = fakeMatches(1);
    cache.push({
      ts: Date.UTC(2026, 0, 2),
      sourceKey: 'bg-1',
      gameType: 'GT_BATTLEGROUNDS',
      result: 'WON',
      turns: 12,
      durationSec: 900,
      bgPlace: 3,
      bgHeroName: '雷诺',
    });
    const { matches } = await setupMatches(doc, cache, 20);
    matches.renderMatches();
    const bgRow = rowsOf(doc).find((r) => r.dataset.matchKey?.includes('bg-1'));
    assert.ok(bgRow, '战棋行要画出来');
    assert.equal(bgRow.querySelectorAll('td')[2]?.textContent, '雷诺');
    const ranked = rowsOf(doc).find((r) => !r.dataset.matchKey?.includes('bg-1'));
    assert.equal(ranked?.querySelectorAll('td')[2]?.textContent, 'class.MAGE', '构筑行照旧写职业');
  });
});

test('NEW-ui-css-02：时间格 = 弹性容器（时间文字 + 笔记标记）；有笔记的行标记可见，无笔记的收起', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const cache = fakeMatches(2);
    cache[1]!.note = '上头了，别再打这套';
    const { matches } = await setupMatches(doc, cache, 20);
    matches.renderMatches();
    const rows = rowsOf(doc);
    assert.equal(rows.length, 2);
    for (const r of rows) {
      const td = r.querySelector('td');
      assert.ok(td, '行没有单元格');
      // 固定表格布局下时间列定宽：标记若直接挂在单元格里，放不下时会被单元格的省略号吞掉（行尾原子行内元素）
      const cell = td.querySelector(':scope > .match-time-cell');
      assert.ok(cell, '时间格缺 .match-time-cell 弹性容器');
      const kids = Array.from(cell.children).map((el) => el.className);
      assert.deepEqual(
        kids,
        ['match-time', 'match-note-mark'],
        `时间格结构变了：${kids.join(' / ')}`,
      );
      assert.ok((cell.querySelector('.match-time')?.textContent ?? '').trim(), '时间文字为空');
    }
    const withNote = rows.find((r) => r.classList.contains('has-note'));
    const noNote = rows.find((r) => !r.classList.contains('has-note'));
    assert.ok(withNote && noNote, '前提：一行有笔记、一行没有');
    const markOf = (r: HTMLElement): HTMLElement =>
      r.querySelector('.match-time-cell > .match-note-mark') as HTMLElement;
    assert.equal(markOf(withNote).style.display, '', '有笔记的行标记被藏起');
    assert.ok(markOf(withNote).getAttribute('data-tip'), '笔记标记缺悬停说明');
    assert.equal(markOf(noNote).style.display, 'none');
  });
});
