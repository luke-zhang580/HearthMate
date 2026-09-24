/**
 * IR-B-06（= IR-H-08，含 G1c-02）：B3-11 把 Duo 分桶之后，渲染层对 `bgDuo*` 零读取。
 *
 * 夹具按审阅报告：3 条 Duo 记录（名次 1、3、4），外加 1 条单人第 4 名作对照。
 *
 * 1. 战绩表名次格：Duo 以前二为胜，第 3 / 4 名必须是 `res-loss`（此前按 place<=4 一律染成胜）；
 * 2. 只打 Duo 的玩家：战绩页战棋统计不再整块消失（只读摘要，IR2-A-01）、指标卡「战棋场均名次」
 *    写 Duo 场均、Duo 有自己的英雄表（前二率列）；
 * 3. 状态页今日会话三格：只有 Duo 局时写 Duo 桶（场均 / 前二率 / 第一率，标签跟着换），两桶都有时
 *    按当前 gameType 选；状态页「战棋分」在 Duo 局读 Duo 分。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const ZH = JSON.parse(fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8')) as Record<
  string,
  string
>;

type Doc = DomContext['document'];

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  st: Record<string, unknown> & {
    expandedMatchKeys: Set<string>;
    matchReplayStep: Map<string, number>;
  };
  setHost(h: Record<string, unknown>): void;
}
interface MatchesModule {
  initAppMatches(host: Record<string, unknown>): void;
  renderMatches(): void;
}
interface ChartsModule {
  renderMatchCharts(recs: unknown[], summary?: unknown): void;
  renderBgOnlyMetrics(summary: unknown): void;
}
interface StripModule {
  renderSessionStrip(session: Record<string, unknown> | null, gameType?: string): void;
  memBgRatingText?: (
    mr: { bgRating?: number; bgDuosRating?: number },
    gameType?: string,
  ) => string | null;
}

const duo = (ts: number, place: number) => ({
  ts,
  sourceKey: `duo-${ts}`,
  gameType: 'GT_BATTLEGROUNDS_DUO',
  myClass: 'NEUTRAL',
  result: place <= 2 ? 'WON' : 'LOST',
  turns: 10,
  durationSec: 900,
  bgPlace: place,
  bgHeroCardId: 'TB_BaconShop_HERO_15',
  bgHeroName: '英雄甲',
});
const DUO_RECS = [duo(1, 1), duo(2, 3), duo(3, 4)];
const SOLO_4 = { ...duo(4, 4), sourceKey: 'solo-4', gameType: 'GT_BATTLEGROUNDS', result: 'WON' };

function initState(extra: Record<string, unknown> = {}): Promise<void> {
  return importRenderer<ContextModule>('shared/context.js').then((ctx) =>
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: ZH,
      settings: { streamerMode: false },
      hs: {},
      game: {},
      ...extra,
    })),
  );
}

const cellClassOf = (doc: Doc, key: string): string =>
  (
    doc.querySelector(
      `#matches-body tr.match-row[data-match-key="source:${key}"] td:nth-child(5)`,
    ) as HTMLElement | null
  )?.className ?? '';

test('IR-B-06 / G1c-02：战绩表名次格按模式判胜负——Duo 第 3 / 4 名是负，单人第 4 名是胜', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    await initState();
    const state = await importRenderer<StateModule>('appMatches/state.js');
    const matches = await importRenderer<MatchesModule>('appMatches.js');
    matches.initAppMatches({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        getMatchSummary: () => new Promise(() => {}),
        getMatchPage: () => new Promise(() => {}),
      },
      syncActionButtons: () => {},
      reconcileMainCardPop: () => {},
      renderDeckLibIfLoaded: () => {},
      scheduleRender: () => {},
    });
    const cache = [...DUO_RECS, SOLO_4];
    Object.assign(state.st, {
      matchesCache: cache,
      matchesTotal: cache.length,
      matchesDisplayLimit: 50,
      matchesRev: 1,
      matchesSummary: null,
      matchesSummaryKey: '',
      lastMatchesFp: '',
      lastMatchesBaseFp: '',
    });
    state.st.expandedMatchKeys.clear();
    state.st.matchReplayStep.clear();
    matches.renderMatches();
    assert.match(cellClassOf(doc, 'duo-1'), /\bres-win\b/, 'Duo 第 1 名');
    assert.match(cellClassOf(doc, 'duo-2'), /\bres-loss\b/, 'Duo 第 3 名不是胜');
    assert.match(cellClassOf(doc, 'duo-3'), /\bres-loss\b/, 'Duo 第 4 名不是胜');
    assert.match(cellClassOf(doc, 'solo-4'), /\bres-win\b/, '单人第 4 名仍是胜');
  });
});

async function setupCharts(doc: Doc): Promise<ChartsModule> {
  await initState();
  const state = await importRenderer<StateModule>('appMatches/state.js');
  state.setHost({ $: (sel: string) => doc.querySelector(sel) });
  return importRenderer<ChartsModule>('appMatches/charts.js');
}

const DUO_ONLY_SUMMARY = {
  w: 1,
  l: 2,
  tied: 0,
  total: 3,
  byClass: {},
  vsClass: {},
  byCoin: {},
  byDuration: {},
  months: { '1970-01': { w: 1, l: 2, tied: 0, total: 3 } },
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
    games: 3,
    placeN: 3,
    placeSum: 8,
    top4: 3,
    top1: 1,
    top2: 1,
    places: [1, 0, 1, 1],
    heroes: {
      TB_BaconShop_HERO_15: {
        name: '英雄甲',
        games: 3,
        placeN: 3,
        placeSum: 8,
        top4: 3,
        top1: 1,
        top2: 1,
      },
    },
  },
};

const text = (doc: Doc, sel: string): string =>
  (doc.querySelector(sel) as HTMLElement | null)?.textContent ?? '';
const hidden = (doc: Doc, id: string): boolean =>
  (doc.getElementById(id) as unknown as HTMLElement | null)?.classList.contains('hidden') ?? true;

test('IR-B-06：只打 Duo——战绩页战棋统计不消失，指标卡写 Duo 场均，Duo 英雄表带前二率', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    charts.renderMatchCharts(DUO_RECS, DUO_ONLY_SUMMARY);
    assert.equal(hidden(doc, 'matches-bg-stats'), false, '战棋统计块不再整块隐藏');
    assert.equal(text(doc, '#matches-bg-avg'), '2.7', '指标卡「战棋场均名次」写 Duo 场均 8/3');
    const rows = [...doc.querySelectorAll('#matches-bg-duo-heroes-body tr')];
    assert.equal(rows.length, 1, 'Duo 有自己的英雄表');
    assert.deepEqual(
      [...rows[0]!.querySelectorAll('td')].map((td) => td.textContent),
      ['英雄甲', '3', '2.7', '33%', '33%'],
      '英雄 / 场次 / 场均 / 前二率 / 第一率',
    );
  });
});

test('IR-B-06-r1：只打 Duo、单人 0 局时，单人英雄表整块隐藏，不留空表头 + 「暂无统计数据」', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    charts.renderMatchCharts(DUO_RECS, DUO_ONLY_SUMMARY);
    assert.equal(hidden(doc, 'matches-bg-stats'), false, '战棋统计块本身仍显示（Duo 有数据）');
    assert.equal(
      hidden(doc, 'matches-bg-heroes-wrap'),
      true,
      '单人英雄表（bgGames=0）应整体隐藏，不是显示空表头 + 空态行',
    );
    assert.equal(
      doc.querySelectorAll('#matches-bg-heroes-body tr').length,
      0,
      '隐藏时不应该还塞一行「暂无统计数据」占位',
    );
  });
});

test('IR2-A-01：摘要未到时战棋统计不按已加载记录现算——指标卡④「—」带加载态、战棋统计卡收起；摘要一到照常', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    charts.renderMatchCharts(DUO_RECS);
    assert.equal(hidden(doc, 'matches-bg-stats'), true, '摘要未到：不拿已加载的 3 局 Duo 现算汇总');
    assert.equal(text(doc, '#matches-bg-avg'), '—');
    assert.ok(
      (doc.getElementById('matches-bg-avg') as unknown as HTMLElement).classList.contains(
        'loading',
      ),
    );
    charts.renderMatchCharts(DUO_RECS, DUO_ONLY_SUMMARY);
    assert.equal(hidden(doc, 'matches-bg-stats'), false);
    assert.equal(hidden(doc, 'matches-bg-duo'), false);
    assert.equal(text(doc, '#matches-bg-avg'), '2.7');
    const values = [...doc.querySelectorAll('#matches-bg-duo-overview .metric.mini > .value')].map(
      (el) => el.textContent,
    );
    assert.deepEqual(values, ['3', '2.7', '33%', '33%']);
    // IR2-E-23：无单人局时单人总览整块收起，不再摆 0 / — / — / —
    assert.equal(
      doc.querySelectorAll('#matches-bg-overview > .metric.mini').length,
      0,
      '只打 Duo：单人总览不该再摆四格空值',
    );
    assert.equal(hidden(doc, 'matches-bg-overview'), true);
  });
});

test('IR2-E-23（用户裁决）：只打 Duo 时顶部战棋四格按 Duo 口径——Duo 局数 / 平均名次 / 前二率 / 最佳名次', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const charts = await setupCharts(doc);
    charts.renderBgOnlyMetrics(DUO_ONLY_SUMMARY);
    assert.equal(hidden(doc, 'matches-bg-metrics'), false);
    // 平均名次 / 最佳名次两格的标签是静态 data-i18n（由整页 applyI18nAttrs 填字，本用例不跑整页 i18n），
    // 所以按键比：四格标签键就是 Duo 口径
    const labelKeys = [...doc.querySelectorAll('#matches-bg-metrics .metric > .label')].map(
      (el) => (el as unknown as HTMLElement).dataset.i18n,
    );
    assert.deepEqual(labelKeys, [
      'matches.metric.bgDuoGames',
      'matches.metric.bgAvgPlace',
      'matches.bgTop2',
      'matches.metric.bgBest',
    ]);
    assert.equal(text(doc, '#matches-bgm-games-label').trim(), ZH['matches.metric.bgDuoGames']);
    assert.equal(text(doc, '#matches-bgm-rate-label').trim(), ZH['matches.bgTop2']);
    // 切语言靠 data-i18n 重写：标签键跟着桶换，不能还留着单人口径的键
    assert.equal(
      (doc.getElementById('matches-bgm-rate-label') as unknown as HTMLElement).dataset.i18n,
      'matches.bgTop2',
    );
    // 3 局名次 1 / 3 / 4：场均 8/3 = 2.7、前二 1/3 = 33%、最佳第 1 名；单人桶 0 局不占位
    const values = [...doc.querySelectorAll('#matches-bg-metrics .metric > .value')].map((el) =>
      (el.textContent ?? '').trim(),
    );
    assert.deepEqual(values, ['3', '2.7', '33%', '1']);
    assert.equal(text(doc, '#matches-bgm-games-sub'), '');

    // 两桶都有局：看单人桶（与指标卡④ 同一取舍），局数副行注明另有几局 Duo
    const soloBucket = {
      games: 2,
      placeN: 2,
      placeSum: 9,
      top4: 1,
      top1: 0,
      places: [0, 0, 1, 0, 0, 1, 0, 0],
      heroes: {},
    };
    charts.renderBgOnlyMetrics({ ...DUO_ONLY_SUMMARY, bg: soloBucket });
    assert.equal(text(doc, '#matches-bgm-games-label').trim(), ZH['matches.metric.bgGames']);
    assert.equal(text(doc, '#matches-bgm-rate-label').trim(), ZH['matches.bgTop4']);
    assert.deepEqual(
      [...doc.querySelectorAll('#matches-bg-metrics .metric > .value')].map((el) =>
        (el.textContent ?? '').trim(),
      ),
      ['2', '4.5', '50%', '3'],
      '单人：局数 2 / 场均 9/2 / 前四 1/2 / 最佳第 3 名',
    );
    assert.equal(
      text(doc, '#matches-bgm-games-sub').trim(),
      ZH['matches.metric.bgDuoExtra']!.replace('{n}', '3'),
    );

    // 摘要缺席 / 范围里有构筑局（调用方传 null）：整行收起
    charts.renderBgOnlyMetrics(null);
    assert.equal(hidden(doc, 'matches-bg-metrics'), true);
  });
});

const DUO_SESSION = {
  wins: 1,
  losses: 2,
  tied: 0,
  bgGames: 0,
  bgDuoGames: 3,
  bgDuoAvgPlace: 2.7,
  bgDuoTop1: 1,
  bgDuoTop2: 1,
  bgDuoRatingDelta: 54,
  bgDuoPlaces: [1, 0, 1, 1],
};

const metricLabelKey = (doc: Doc, metric: string): string =>
  (doc.querySelector(`[data-metric="${metric}"] .label`) as HTMLElement | null)?.getAttribute(
    'data-i18n',
  ) ?? '';

test('IR-B-06：状态页今日会话三格——只有 Duo 局写 Duo 桶，两桶都有时按当前 gameType 选', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    await initState();
    const mod = await importRenderer<StripModule>('ui/sessionStrip.js');

    mod.renderSessionStrip(DUO_SESSION);
    assert.equal(text(doc, '#st-session-bgavg'), '2.7', '只有 Duo：场均不再是「—」');
    assert.equal(text(doc, '#st-session-bgtop4'), '33%', 'Duo 看前二率 1/3');
    assert.equal(text(doc, '#st-session-bgtop1'), '33%');
    assert.equal(metricLabelKey(doc, 'bgTop4'), 'session.metric.duoTop2', '标签跟着换成前二率');
    assert.equal(text(doc, '[data-metric="bgTop4"] .label'), ZH['session.metric.duoTop2']);

    const both = {
      ...DUO_SESSION,
      bgGames: 2,
      bgAvgPlace: 4.5,
      bgTop1: 0,
      bgTop4: 1,
    };
    mod.renderSessionStrip(both, 'GT_BATTLEGROUNDS_DUO');
    assert.equal(text(doc, '#st-session-bgavg'), '2.7', 'Duo 局里看 Duo 桶');
    mod.renderSessionStrip(both, 'GT_BATTLEGROUNDS');
    assert.equal(text(doc, '#st-session-bgavg'), '4.5', '单人局里看单人桶');
    assert.equal(text(doc, '#st-session-bgtop4'), '50%');
    assert.equal(metricLabelKey(doc, 'bgTop4'), 'session.metric.bgTop4', '标签换回前四率');
    mod.renderSessionStrip(both);
    assert.equal(text(doc, '#st-session-bgavg'), '4.5', '不在对局里：有单人局先看单人');
  });
});

test('IR-B-06：状态页「战棋分」在 Duo 局读 Duo 分（侧车 bgDuosRating），不拿单人分顶替', async () => {
  await withDom('<div></div>', async () => {
    await initState();
    const mod = await importRenderer<StripModule>('ui/sessionStrip.js');
    assert.equal(typeof mod.memBgRatingText, 'function');
    const fn = mod.memBgRatingText!;
    const mr = { bgRating: 6100, bgDuosRating: 4200 };
    assert.equal(fn(mr, 'GT_BATTLEGROUNDS'), '战棋分 6100');
    assert.equal(fn(mr, undefined), '战棋分 6100');
    assert.match(fn(mr, 'GT_BATTLEGROUNDS_DUO') ?? '', /4200/);
    assert.doesNotMatch(fn(mr, 'GT_BATTLEGROUNDS_DUO') ?? '', /6100/);
    assert.equal(fn({ bgRating: 6100 }, 'GT_BATTLEGROUNDS_DUO'), null, '没读到 Duo 分就不写');
  });
});
