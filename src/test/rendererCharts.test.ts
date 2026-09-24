/**
 * 战绩页趋势图 / 段位折线的行为测试（改进计划 UI-12 / UI-13 / UI-17）。
 *
 * 在 index.html 真 body 上跑真 appMatches/charts.renderMatchCharts，断言刻度文本与定位、
 * 折线的缩放方式、以及图表的文字替代。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

interface ChartsModule {
  renderMatchCharts(recs: unknown[], summary?: unknown): void;
  trendTicks(maxN: number): [number, string][];
}

type Doc = DomContext['document'];

const bucket = (w: number, l: number, tied = 0) => ({ w, l, tied, total: w + l + tied });

function summaryOf(months: Record<string, ReturnType<typeof bucket>>) {
  const all = Object.values(months).reduce(
    (a, b) => ({ w: a.w + b.w, l: a.l + b.l, tied: a.tied + b.tied, total: a.total + b.total }),
    { w: 0, l: 0, tied: 0, total: 0 },
  );
  return { ...all, byClass: {}, vsClass: {}, byCoin: {}, byDuration: {}, months };
}

async function setup(doc: Doc): Promise<ChartsModule> {
  const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
    'shared/context.js',
  );
  ctx.initSharedState(() => ({
    lang: 'zh-CN',
    i18n: {
      'matches.monthBar': '{ym} · {n} 场 · {rate}%',
      'matches.trendAria': '按月趋势：{list}',
      'matches.rankTrend': '段位走势',
      'matches.rankTrendAria': '段位走势：{n} 个点，最近 {last}',
      'matches.streakWin': '连胜 {n}',
      'matches.streakLoss': '连败 {n}',
      'matches.streakDirWin': '连胜',
      'matches.streakDirLoss': '连败',
    },
    settings: {},
  }));
  const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
    'appMatches/state.js',
  );
  state.setHost({ $: (sel: string) => doc.querySelector(sel) });
  return importRenderer<ChartsModule>('appMatches/charts.js');
}

const tickTexts = (doc: Doc): string[] =>
  [...doc.querySelectorAll('#matches-trend-ticks .tick')].map((el) => el.textContent ?? '');

test('趋势图纵轴：中间刻度是场次 round(max/2)，按真实比例定位，不再写「50%」（UI-12）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    charts.renderMatchCharts([], summaryOf({ '2026-07': bucket(2, 1), '2026-08': bucket(4, 3) }));
    assert.deepEqual(tickTexts(doc), ['7', '4', '0']);
    const mid = doc.querySelectorAll('#matches-trend-ticks .tick')[1] as unknown as HTMLElement;
    // 4 / 7 的高度 → 距顶 (1 - 4/7)
    assert.equal(mid.style.top, `${(1 - 4 / 7) * 100}%`);
    const lines = [...doc.querySelectorAll('#matches-trend-chart .grid-line')].map(
      (el) => (el as unknown as HTMLElement).style.top,
    );
    assert.deepEqual(
      lines,
      [...doc.querySelectorAll('#matches-trend-ticks .tick')].map(
        (el) => (el as unknown as HTMLElement).style.top,
      ),
      '网格线与刻度必须同一坐标',
    );
    assert.ok(!tickTexts(doc).some((t) => t.includes('%')));
  });
});

test('trendTicks：max=1 时中值与顶重合，省掉；max=2 中值 1 正中', () => {
  // 纯函数，不需要 DOM；这里只借用产物树里的同一份实现
  return withDom('<div></div>', async () => {
    const { trendTicks } = await importRenderer<ChartsModule>('appMatches/charts.js');
    assert.deepEqual(trendTicks(1), [
      [0, '1'],
      [1, '0'],
    ]);
    assert.deepEqual(trendTicks(2), [
      [0, '2'],
      [0.5, '1'],
      [1, '0'],
    ]);
  });
});

/** 两条带段位的记录（matchRankScore 能算出分），时间递增 */
function rankedRecs(): unknown[] {
  const base = {
    result: 'WON',
    myClass: 'MAGE',
    oppClass: 'HUNTER',
    turns: 5,
    gameType: 'GT_RANKED',
  };
  return [
    { ...base, ts: 1_750_000_000_000, rank: { league: 3, stars: 2 } },
    { ...base, ts: 1_750_000_100_000, rank: { league: 2, stars: 5 } },
    { ...base, ts: 1_750_000_200_000, rank: { league: 1, stars: 0, legend: 1234 } },
  ];
}

test('段位折线：svg 非等比铺满、线宽不随缩放变；末点圆与标注是 HTML 百分比定位（UI-13）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    charts.renderMatchCharts(rankedRecs());
    const chart = doc.getElementById('matches-rank-chart') as HTMLElement;
    assert.notEqual(chart.style.display, 'none', '用例前提：记录足够画折线');
    const svg = chart.querySelector('svg.rank-spark');
    assert.ok(svg, '缺 svg.rank-spark');
    assert.equal(svg.getAttribute('preserveAspectRatio'), 'none');
    assert.equal(
      svg.querySelector('polyline')?.getAttribute('vector-effect'),
      'non-scaling-stroke',
    );
    assert.equal(svg.querySelector('circle, text'), null, 'svg 里不该再有会被拉变形的圆 / 字');
    const dot = chart.querySelector('.rank-spark-wrap > .rank-spark-dot') as HTMLElement | null;
    assert.ok(dot, '末点圆应是 HTML 节点');
    assert.match(dot.style.left, /%$/);
    assert.match(dot.style.top, /%$/);
  });
});

test('图表有文字替代：趋势图逐月一句、段位折线点数 + 最近段位；空态不留旧文字（UI-17）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    charts.renderMatchCharts(
      rankedRecs(),
      summaryOf({ '2026-07': bucket(2, 1), '2026-08': bucket(4, 3) }),
    );
    const trend = doc.getElementById('matches-trend-chart')!;
    assert.equal(trend.getAttribute('role'), 'img');
    assert.equal(
      trend.getAttribute('aria-label'),
      '按月趋势：2026-07 · 3 场 · 67% · 2026-08 · 7 场 · 57%',
    );
    const spark = doc.querySelector('#matches-rank-chart .rank-spark-wrap')!;
    assert.equal(spark.getAttribute('role'), 'img');
    assert.match(spark.getAttribute('aria-label') ?? '', /^段位走势：3 个点，最近 /);
    assert.equal(spark.querySelector('svg')?.getAttribute('aria-hidden'), 'true');

    charts.renderMatchCharts([], summaryOf({}));
    charts.renderMatchCharts([{ ts: 1, result: 'WON' }]);
    assert.equal(
      doc.getElementById('matches-trend-chart')!.getAttribute('aria-label')?.includes('2026-07'),
      false,
      '数据换了，文字替代还是旧的',
    );
  });
});

test('IR-H2-04：本地回退的分职业 / 对阵职业 / 按时长不数战棋局（不再多一行「未知」）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    charts.renderMatchCharts([
      {
        ts: 1,
        result: 'WON',
        turns: 8,
        durationSec: 300,
        gameType: 'GT_RANKED',
        myClass: 'MAGE',
        oppClass: 'DRUID',
      },
      {
        ts: 2,
        result: 'WON',
        turns: 12,
        durationSec: 1200,
        gameType: 'GT_BATTLEGROUNDS',
        bgPlace: 3,
        bgHeroName: 'Hero',
      },
    ]);
    const rows = (sel: string) => doc.querySelectorAll(`${sel} .bar-row`).length;
    assert.equal(rows('#stats-by-class'), 1, '战棋局不进分职业');
    assert.equal(rows('#stats-vs-class'), 1, '战棋局不进对阵职业');
    assert.equal(rows('#stats-by-duration'), 1, '战棋局（20 分钟）不进按时长');
  });
});

test('D2-30 #5：连胜指标卡补大数，与同排「场次」「战棋场均」一致；胶囊降为副行', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    const numEl = (): HTMLElement =>
      doc.getElementById('matches-streak-n') as unknown as HTMLElement;
    const badgeEl = (): HTMLElement =>
      doc.getElementById('matches-streak') as unknown as HTMLElement;

    // 3 连胜（时间倒序取首条）：大数是「3」，胶囊是 ok 态、带方向文案，不再隐藏
    charts.renderMatchCharts([
      { ts: 3, result: 'WON' },
      { ts: 2, result: 'WON' },
      { ts: 1, result: 'WON' },
    ]);
    assert.equal(numEl().textContent, '3', '连胜大数应显示原始计数，不是百分比或胶囊文案');
    assert.equal(numEl().className, 'value', '有连胜时大数不该带 empty');
    assert.ok(!badgeEl().classList.contains('hidden'), '有连胜时副行胶囊应露出');
    assert.ok(badgeEl().classList.contains('ok'), '连胜胶囊应走 ok 六态');
    // IR2-E-25：胶囊只说方向，不再复述大数（「3」下面再挂「连胜 3」）；完整说法在大数的 tip 里
    assert.equal((badgeEl().textContent ?? '').trim(), '连胜');
    assert.equal(numEl().getAttribute('data-tip'), '连胜 3');

    // 2 连败：大数「2」、胶囊 err 态
    charts.renderMatchCharts([
      { ts: 2, result: 'LOST' },
      { ts: 1, result: 'LOST' },
    ]);
    assert.equal(numEl().textContent, '2');
    assert.ok(badgeEl().classList.contains('err'));
    assert.equal((badgeEl().textContent ?? '').trim(), '连败');

    // 无连胜可算（0 条记录）：大数回到「—」空值态，胶囊重新隐藏
    charts.renderMatchCharts([], summaryOf({}));
    assert.equal(numEl().textContent, '—');
    assert.equal(numEl().className, 'value empty');
    assert.ok(badgeEl().classList.contains('hidden'), '无连胜时副行胶囊应重新隐藏');
  });
});

test('IR2-E-25：按时长条形统计固定按 短 / 中 / 长 排，不按样本数（摘要与本地回退两条路径）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    const order = (): string[] =>
      [...doc.querySelectorAll('#stats-by-duration .bar-row .bar-label')].map((el) =>
        (el.textContent ?? '').trim(),
      );
    // 摘要：长局最多、短局最少——旧实现按局数排成「长 / 中 / 短」
    charts.renderMatchCharts([], {
      ...summaryOf({ '2026-08': bucket(10, 6) }),
      byDuration: { long: bucket(6, 4), short: bucket(1, 0), mid: bucket(3, 2) },
    });
    assert.deepEqual(order(), [
      'matches.filter.durShort',
      'matches.filter.durMid',
      'matches.filter.durLong',
    ]);
    // 本地回退（摘要未到）：同样固定顺序
    const rec = (ts: number, durationSec: number): Record<string, unknown> => ({
      ts,
      result: 'WON',
      gameType: 'GT_RANKED',
      myClass: 'MAGE',
      oppClass: 'DRUID',
      durationSec,
    });
    charts.renderMatchCharts([rec(1, 1200), rec(2, 1300), rec(3, 1400), rec(4, 600), rec(5, 60)]);
    assert.deepEqual(order(), [
      'matches.filter.durShort',
      'matches.filter.durMid',
      'matches.filter.durLong',
    ]);
  });
});

test('IR2-E-17：战棋统计卡的名次墙与「今日会话」同一份实现——单人第 5–8 名挂 .bottom（红柱）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setup(doc);
    const recs = [1, 2, 3, 4, 5, 6, 7, 8].map((place) => ({
      ts: place,
      result: place <= 4 ? 'WON' : 'LOST',
      gameType: 'GT_BATTLEGROUNDS',
      bgPlace: place,
      bgHeroCardId: 'TB_BaconShop_HERO_01',
      bgHeroName: 'Hero',
    }));
    charts.renderMatchCharts(recs);
    const cols = [...doc.querySelectorAll('#matches-bg-overview .bg-place-wall .col')];
    assert.equal(cols.length, 8, '单人名次墙 8 档');
    assert.deepEqual(
      cols.map((c) => c.classList.contains('bottom')),
      [false, false, false, false, true, true, true, true],
      '统计墙第 5–8 名应与会话墙同为 .bottom（修前全绿）',
    );
    assert.equal(doc.querySelectorAll('#matches-bg-overview .bg-place-wall').length, 1);
  });
});
