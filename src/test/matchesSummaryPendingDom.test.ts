/**
 * IR2-A-01 / IR2-C-03：战绩页的指标卡 / 图表 / 分享图只认宿主摘要（createMainApp + 假桥，真 index.html）。
 *
 * 修前摘要缺席（请求在途 / 失败退避中）时，渲染层在「已加载页」（最近 200 × n 局）上现算整套汇总：
 * 场次写成已加载条数、胜率是那几局的胜率、分职业 / 月趋势只含这几局，此时点「分享」出的图把局部
 * 数字当全量写进日期范围与前 5 职业，界面没有任何标示；连胜回退还把「结果」筛选算进去（C-03）。
 *
 * 锁住：
 *   · 摘要在途：表格照常列出已加载的局；指标卡写「—」并带 `loading` 类、场次副行写「统计加载中…」；
 *     四宫格给骨架（`aria-busy`），趋势柱不按本地记录分月；「分享」按钮禁用；
 *   · 摘要到了：数值逐项等于摘要（全量 60 局，不是已加载的 3 局），分享可用；
 *   · 换筛选后摘要失败：写「统计暂不可用，正在重试」，仍不回退本地；退避重试拿到摘要后连胜只读摘要，
 *     不看「结果」筛选（筛「只看负」时不再闪出「连败 = 已加载败局数」）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Event } from 'happy-dom';
import type { HTMLButtonElement, HTMLElement, HTMLSelectElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, flush, sleep, ZH } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const DAY = 86_400_000;
const T0 = Date.UTC(2026, 0, 10, 12);

const rec = (i: number, result: 'WON' | 'LOST') => ({
  ts: T0 + i * DAY,
  sourceKey: `m-${i}`,
  recordKey: `source:m-${i}`,
  result,
  turns: 8,
  durationSec: 300,
  gameType: 'GT_RANKED',
  formatType: 'FT_STANDARD',
  myClass: 'MAGE',
  oppClass: 'DRUID',
});

/** 已加载页只有 3 局（旧→新：胜 负 胜）；宿主的全量摘要是 60 局 40 胜 20 负、连胜 5 */
const PAGE = [rec(0, 'WON'), rec(1, 'LOST'), rec(2, 'WON')];

const bucket = (w: number, l: number) => ({ w, l, tied: 0, total: w + l });

const summaryOf = (w: number, l: number, streak: { result: string; count: number }) => ({
  ...bucket(w, l),
  byClass: { MAGE: bucket(w, l) },
  vsClass: { DRUID: bucket(w, l) },
  months: { '2026-01': bucket(w, l) },
  byCoin: {},
  byDuration: { mid: bucket(w, l) },
  facets: {
    gameTypes: ['GT_RANKED'],
    myClasses: ['MAGE'],
    formatTypes: ['FT_STANDARD'],
    months: ['2026-01'],
    oppClasses: ['DRUID'],
  },
  firstTs: T0 - 100 * DAY,
  lastTs: T0 + 2 * DAY,
  streak,
  bg: {
    games: 0,
    placeN: 0,
    placeSum: 0,
    top4: 0,
    top1: 0,
    places: [0, 0, 0, 0, 0, 0, 0, 0],
    heroes: {},
  },
  scope: 'active',
});

test('IR2-A-01 / C-03：摘要是唯一数据源——在途骨架且分享禁用 / 到了逐项等于摘要 / 失败不回退 / 连胜不看结果筛选', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const { document: doc } = ctx;
    let mode: 'defer' | 'fail' | 'reply' = 'defer';
    let settle: ((value: unknown) => void) | null = null;
    let next: unknown = null;
    const bridge = fakeBridge<object>(baseState() as AppState);
    bridge.reply('getMatchPage', () => Promise.resolve({ records: PAGE, total: 3, archived: 0 }));
    bridge.reply('getMatchSummary', () => {
      if (mode === 'fail') return Promise.reject(new Error('store busy'));
      if (mode === 'defer') {
        return new Promise((resolve) => {
          settle = resolve;
        });
      }
      return Promise.resolve(next);
    });
    const mod = await importRenderer<MainAppModule>('app.js');
    const app = mod.createMainApp(bridge.api);
    await app.start();
    await flush();
    ctx.query<HTMLElement>('.nav-btn[data-tab="matches"]').click();
    app.render();
    await flush();
    app.render();

    const text = (sel: string): string => (doc.querySelector(sel)?.textContent ?? '').trim();
    const has = (sel: string, cls: string): boolean =>
      (doc.querySelector(sel) as HTMLElement | null)?.classList.contains(cls) ?? false;
    const share = (): HTMLButtonElement => ctx.byId<HTMLButtonElement>('btn-share-image');

    await t.test('摘要在途：指标卡「—」带加载态、四宫格骨架、趋势不按本地分月、分享禁用', () => {
      assert.equal(doc.querySelectorAll('#matches-body tr.match-row').length, 3, '表格照常');
      assert.equal(text('#matches-games'), '—', '修前：场次 = 已加载的 3 局');
      assert.ok(has('#matches-games', 'loading'));
      assert.equal(text('#winrate'), '—', '修前：胜率 = 已加载 3 局的 66.7%');
      assert.ok(has('#winrate', 'loading'));
      assert.equal(text('#matches-games-sub'), ZH['matches.summaryLoading']);
      assert.equal(text('#matches-streak-n'), '—');
      assert.ok(has('#matches-streak-n', 'loading'));
      assert.equal(doc.querySelectorAll('#stats-by-class .bar-row').length, 0, '不现算分职业');
      assert.equal(doc.querySelector('#stats-by-class')?.getAttribute('aria-busy'), 'true');
      assert.equal(doc.querySelectorAll('#matches-trend-chart .trend-col').length, 0);
      assert.equal(share().disabled, true, '摘要就绪前「分享」禁用，不把局部数字当全量出图');
    });

    await t.test('摘要到了：数值逐项等于摘要（全量），骨架撤掉，分享可用', async () => {
      assert.ok(settle, '摘要请求应当已经发出');
      (settle as (value: unknown) => void)(summaryOf(40, 20, { result: 'WON', count: 5 }));
      await flush();
      app.render();
      assert.equal(text('#matches-games'), '60');
      assert.equal(has('#matches-games', 'loading'), false);
      assert.equal(text('#winrate'), '66.7%');
      assert.equal(text('#matches-streak-n'), '5');
      assert.equal(doc.querySelectorAll('#stats-by-class .bar-row').length, 1);
      assert.equal(doc.querySelector('#stats-by-class')?.hasAttribute('aria-busy'), false);
      assert.equal(doc.querySelectorAll('#matches-trend-chart .trend-col').length, 1);
      assert.equal(share().disabled, false);
    });

    await t.test(
      '换筛选后摘要失败：写「统计暂不可用」、不回退本地；重试拿到摘要后连胜只读摘要',
      async () => {
        mode = 'fail';
        const result = ctx.byId<HTMLSelectElement>('match-filter-result');
        result.value = 'LOST';
        result.dispatchEvent(new Event('change'));
        await flush();
        app.render();
        assert.equal(doc.querySelectorAll('#matches-body tr.match-row').length, 1, '只剩那一局负');
        assert.equal(text('#matches-games'), '—');
        assert.equal(text('#matches-games-sub'), ZH['matches.summaryUnavailable']);
        assert.equal(text('#stats-by-class'), ZH['matches.summaryUnavailable']);
        // 修前：本地回退把「结果 = 负」算进连胜，显示「连败 1」
        assert.equal(text('#matches-streak-n'), '—');
        assert.equal(share().disabled, true);

        // 宿主摘要剔除「结果」筛选算连胜（`MatchFilter::without_result`）：最新一局是胜 → 连胜 1
        mode = 'reply';
        next = summaryOf(0, 20, { result: 'WON', count: 1 });
        await sleep(1_200); // 摘要失败按筛选键退避重试，首拍 1 s
        await flush();
        app.render();
        assert.equal(text('#matches-games'), '20');
        assert.equal(text('#matches-streak-n'), '1');
        assert.ok(has('#matches-streak', 'ok'), '是连胜，不是连败');
        assert.equal(share().disabled, false);
      },
    );

    // 摘要 / 分页拉取是异步的：关窗前让它们落地，免得回调打到已销毁的文档上
    await flush();
  });
});
