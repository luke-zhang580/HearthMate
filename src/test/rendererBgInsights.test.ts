/**
 * 战棋 MMR 曲线、Duo 汇总与今日会话回顾（F1-04，WP-4B；Duo 分桶 B3-11 已进契约，这里补展示）。
 *
 * - 纯函数（shared/matchInsights）：单人 / Duo 两条 MMR 序列、首末差、带符号差；
 * - 战绩页战棋统计卡：只有 Duo 局时卡片照样出现，Duo 汇总四格 + 4 档名次墙，两条 MMR 曲线复用
 *   段位曲线的折线组件（同一套 .rank-spark 结构与文字替代）；
 * - 「今日会话回顾」卡：胜负 + 连胜，单人 / Duo 各一组；「今日会话」开关关掉或今天没对局时隐藏。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import {
  bgRatingSeries,
  isBattlegroundsDuoType,
  ratingSeriesStats,
  signedDelta,
} from '../shared/matchInsights.js';

const ROOT = path.resolve(__dirname, '../..');
const ZH = JSON.parse(fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8')) as Record<
  string,
  string
>;

type Doc = DomContext['document'];

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface ChartsModule {
  renderMatchCharts(recs: unknown[], summary?: unknown): void;
}
interface BgInsightsModule {
  renderSessionReview(): void;
}

test('bgRatingSeries：单人 / Duo 分两条、按时间排序，没读到分与非战棋局跳过', () => {
  const series = bgRatingSeries([
    { ts: 30, gameType: 'GT_BATTLEGROUNDS', bgRating: 6100 },
    { ts: 10, gameType: 'GT_BATTLEGROUNDS', bgRating: 6000 },
    { ts: 20, gameType: 'GT_BATTLEGROUNDS_DUO', bgRating: 4200 },
    { ts: 40, gameType: 'GT_BATTLEGROUNDS_DUO_FRIENDLY', bgRating: 4150 },
    { ts: 50, gameType: 'GT_BATTLEGROUNDS', bgRating: 0 },
    { ts: 60, gameType: 'GT_BATTLEGROUNDS' },
    { ts: 70, gameType: 'GT_RANKED', bgRating: 9999 },
  ]);
  assert.deepEqual(
    series.solo.map((p) => p.rating),
    [6000, 6100],
  );
  assert.deepEqual(
    series.duo.map((p) => p.rating),
    [4200, 4150],
  );
  assert.deepEqual(ratingSeriesStats(series.solo), {
    first: 6000,
    last: 6100,
    delta: 100,
    min: 6000,
    max: 6100,
  });
  assert.equal(ratingSeriesStats([]), null);
  assert.equal(signedDelta(86), '+86');
  assert.equal(signedDelta(-50), '-50');
  assert.equal(signedDelta(0), '0');
  assert.equal(signedDelta(undefined), '—');
  assert.ok(isBattlegroundsDuoType('GT_BATTLEGROUNDS_DUO_VS_AI'));
  assert.ok(!isBattlegroundsDuoType('GT_BATTLEGROUNDS'));
});

const bucket = (w: number, l: number) => ({ w, l, tied: 0, total: w + l });

function summaryWithDuoOnly() {
  return {
    ...bucket(3, 1),
    byClass: {},
    vsClass: {},
    byCoin: {},
    byDuration: {},
    months: { '2026-09': bucket(3, 1) },
    bg: {
      games: 0,
      placeN: 0,
      placeSum: 0,
      top4: 0,
      top1: 0,
      places: [0, 0, 0, 0, 0, 0, 0, 0],
      heroes: {},
    },
    bgDuo: {
      games: 4,
      placeN: 4,
      placeSum: 9,
      top4: 4,
      top1: 1,
      top2: 3,
      places: [1, 2, 0, 1],
      heroes: {},
    },
  };
}

async function setupCharts(doc: Doc): Promise<ChartsModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: ZH, settings: {} }));
  const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
    'appMatches/state.js',
  );
  state.setHost({ $: (sel: string) => doc.querySelector(sel) });
  return importRenderer<ChartsModule>('appMatches/charts.js');
}

const bgRec = (ts: number, gameType: string, bgRating: number, bgPlace: number) => ({
  ts,
  sourceKey: `bg-${ts}`,
  result: bgPlace <= (gameType.includes('DUO') ? 2 : 4) ? 'WON' : 'LOST',
  gameType,
  bgPlace,
  bgRating,
  bgHeroCardId: 'TB_BaconShop_HERO_01',
  bgHeroName: '英雄',
});

test('战棋统计卡：只有 Duo 局也出现，Duo 汇总四格 + 4 档名次墙，单人 / Duo 两条 MMR 曲线', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    const recs = [
      bgRec(1, 'GT_BATTLEGROUNDS', 6000, 5),
      bgRec(2, 'GT_BATTLEGROUNDS', 6100, 2),
      bgRec(3, 'GT_BATTLEGROUNDS_DUO', 4200, 1),
      bgRec(4, 'GT_BATTLEGROUNDS_DUO', 4150, 4),
    ];
    charts.renderMatchCharts(recs, summaryWithDuoOnly());
    const card = doc.getElementById('matches-bg-stats') as unknown as HTMLElement;
    assert.equal(card.classList.contains('hidden'), false, '单人 0 局、Duo 有局：卡片照样出现');

    const duo = doc.getElementById('matches-bg-duo') as unknown as HTMLElement;
    assert.equal(duo.classList.contains('hidden'), false);
    const values = [...doc.querySelectorAll('#matches-bg-duo-overview .metric.mini > .value')].map(
      (el) => el.textContent,
    );
    assert.deepEqual(values, ['4', '2.3', '75%', '25%'], '场次 / 场均 9/4 / 前二 3/4 / 第一 1/4');
    const cols = [...doc.querySelectorAll('#matches-bg-duo-overview .bg-place-wall .col')];
    assert.equal(cols.length, 4, 'Duo 名次墙 4 档');
    assert.deepEqual(
      cols.map((c) => c.classList.contains('bottom')),
      [false, false, true, true],
      'Duo 以前二为胜',
    );
    // IR2-E-23：单人 0 局时不再先摆一行 0 / — / — / — 的单人四格（Duo 也不混进来）
    assert.equal(
      doc.querySelectorAll('#matches-bg-overview > .metric.mini').length,
      0,
      '只打 Duo：单人总览不该再摆四格空值',
    );
    assert.ok(
      (doc.getElementById('matches-bg-overview') as unknown as HTMLElement).classList.contains(
        'hidden',
      ),
    );

    const rating = doc.getElementById('matches-bg-rating') as unknown as HTMLElement;
    assert.equal(rating.classList.contains('hidden'), false);
    const solo = doc.getElementById('matches-bg-rating-solo') as unknown as HTMLElement;
    const duoCurve = doc.getElementById('matches-bg-rating-duo') as unknown as HTMLElement;
    assert.match(solo.querySelector('.hint')?.textContent ?? '', /单人 MMR：6100（区间 \+100）/);
    assert.match(duoCurve.querySelector('.hint')?.textContent ?? '', /双人 MMR：4150（区间 -50）/);
    const wrap = solo.querySelector('.rank-spark-wrap');
    assert.ok(wrap, '复用段位曲线的折线组件');
    assert.equal(wrap.getAttribute('role'), 'img');
    assert.match(wrap.getAttribute('aria-label') ?? '', /单人 MMR 曲线：2 个点，最近 6100/);
    assert.equal(solo.querySelector('svg.rank-spark')?.getAttribute('preserveAspectRatio'), 'none');
  });
});

test('战棋统计卡：MMR 不足两个点不画曲线；摘要没有 Duo 桶时 Duo 汇总隐藏', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    const summary = {
      ...summaryWithDuoOnly(),
      bg: {
        games: 1,
        placeN: 1,
        placeSum: 3,
        top4: 1,
        top1: 0,
        places: [0, 0, 1, 0, 0, 0, 0, 0],
        heroes: {},
      },
      bgDuo: undefined,
    };
    charts.renderMatchCharts([bgRec(1, 'GT_BATTLEGROUNDS', 6000, 3)], summary);
    assert.ok(
      (doc.getElementById('matches-bg-duo') as unknown as HTMLElement).classList.contains('hidden'),
    );
    assert.ok(
      (doc.getElementById('matches-bg-rating') as unknown as HTMLElement).classList.contains(
        'hidden',
      ),
      '一个点画不成线',
    );
  });
});

test('今日会话回顾：胜负 + 连胜，单人 / Duo 各一组；开关关掉或今天没对局时隐藏', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const state = {
      lang: 'zh-CN',
      i18n: ZH,
      settings: { showSession: true },
      session: {
        wins: 3,
        losses: 2,
        tied: 0,
        streak: { result: 'WON', count: 2 },
        bgGames: 2,
        bgAvgPlace: 3.5,
        bgPlaces: [1, 0, 0, 0, 0, 1, 0, 0],
        bgTop1: 1,
        bgTop4: 1,
        bgRatingDelta: 86,
        bgDuoGames: 2,
        bgDuoAvgPlace: 2.5,
        bgDuoTop1: 0,
        bgDuoTop2: 1,
        bgDuoRatingDelta: -30,
        bgDuoPlaces: [0, 1, 0, 1],
      } as Record<string, unknown> | null,
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const mod = await importRenderer<BgInsightsModule>('appMatches/bgInsights.js');
    const card = doc.getElementById('matches-session') as unknown as HTMLElement;
    mod.renderSessionReview();
    assert.equal(card.classList.contains('hidden'), false);
    assert.equal(doc.getElementById('matches-session-record')?.textContent, '3-2 · 连胜 2');
    const buckets = [...doc.querySelectorAll('#matches-session-body .session-bucket')];
    assert.equal(buckets.length, 2);
    assert.equal(buckets[0]!.querySelector('h3')?.textContent, ZH['matches.session.solo']);
    assert.equal(buckets[1]!.querySelector('h3')?.textContent, ZH['matches.session.duo']);
    const vals = (i: number): string[] =>
      [...buckets[i]!.querySelectorAll('.metric.mini > .value')].map((el) => el.textContent ?? '');
    assert.deepEqual(vals(0), ['2', '3.5', '50%', '50%', '+86']);
    assert.deepEqual(vals(1), ['2', '2.5', '50%', '0%', '-30']);
    assert.equal(buckets[0]!.querySelectorAll('.bg-place-wall .col').length, 8);
    assert.equal(buckets[1]!.querySelectorAll('.bg-place-wall .col').length, 4);

    state.settings.showSession = false;
    mod.renderSessionReview();
    assert.ok(card.classList.contains('hidden'), '「今日会话」关掉就不出');

    state.settings.showSession = true;
    state.session = { wins: 0, losses: 0, tied: 0, bgGames: 0 };
    mod.renderSessionReview();
    assert.ok(card.classList.contains('hidden'), '今天还没对局不出空卡');
  });
});

test('IR-H2-04：只打了战棋的一天——会话回顾照样出卡，头部写「今日战棋 n 局，不计胜负」，只有战棋两组', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    // 宿主新口径：wins / losses / tied 只算非战棋，当天只打了战棋时三者全 0（旧口径会把前四记成胜）
    const state = {
      lang: 'zh-CN',
      i18n: ZH,
      settings: { showSession: true },
      session: {
        wins: 0,
        losses: 0,
        tied: 0,
        bgGames: 2,
        bgAvgPlace: 3.5,
        bgPlaces: [1, 0, 0, 0, 0, 1, 0, 0],
        bgTop1: 1,
        bgTop4: 1,
        bgRatingDelta: 86,
        bgDuoGames: 1,
        bgDuoAvgPlace: 2,
        bgDuoTop1: 0,
        bgDuoTop2: 1,
        bgDuoPlaces: [0, 1, 0, 0],
      } as Record<string, unknown>,
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const mod = await importRenderer<BgInsightsModule>('appMatches/bgInsights.js');
    const card = doc.getElementById('matches-session') as unknown as HTMLElement;
    mod.renderSessionReview();
    assert.equal(
      card.classList.contains('hidden'),
      false,
      '旧实现按 wins+losses+tied 判空，整卡消失',
    );
    assert.equal(
      doc.getElementById('matches-session-record')?.textContent,
      ZH['session.bgOnlyToday']!.replace('{n}', '3'),
      '头部不写「0-0」，说明今天只打了战棋（单人 2 + Duo 1）',
    );
    assert.equal(doc.querySelectorAll('#matches-session-body .session-bucket').length, 2);
  });
});
